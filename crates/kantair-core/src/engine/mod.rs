//! Real-time `HostEngine` (multi-mic UDP mixer + DSP + WASAPI/output) and `MicEngine` (capture + UDP TX).

use std::collections::{HashMap, VecDeque};
use std::io::{BufRead, BufReader, Write};
use std::net::{IpAddr, SocketAddr, TcpListener, TcpStream, UdpSocket};
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use kantair_protocol::{
    decode_packet, encode_packet, AudioPacketHeader, CodecKind, ControlMessage, JitterPreset,
    PacketFlags, PairingUri, DEFAULT_AUDIO_PORT, DEFAULT_CONTROL_PORT, MAX_PACKET_LEN,
    MDNS_SERVICE_TYPE,
};
use ringbuf::traits::{Consumer, Observer, Producer, Split};
use ringbuf::HeapRb;
use serde::{Deserialize, Serialize};

use crate::audio::{
    AudioInputStream, AudioOutputStream, FRAME_SAMPLES_5MS, INPUT_RING_SAMPLES, SAMPLE_RATE_HZ,
};
use crate::codec::{AudioCodec, OpusCodec, Pcm16Codec};
use crate::dsp::{db_to_linear, ChannelStrip, EchoSuppressor, MasterBus};
use crate::jitter::JitterBuffer;
use crate::net::{detect_lan_ipv4, render_pairing_qr_svg, MdnsAdvertiser};

const MAX_CLIENTS: u8 = 8;
const MAX_HOST_EVENTS: usize = 12;

/// RAII guard requesting 1 ms timer resolution on Windows (`timeBeginPeriod(1)`),
/// eliminating the default 15.6 ms OS sleep granularity that starves 5 ms audio frames.
struct HighResTimerGuard;

impl HighResTimerGuard {
    fn acquire() -> Self {
        #[cfg(target_os = "windows")]
        unsafe {
            #[link(name = "winmm")]
            extern "system" {
                fn timeBeginPeriod(u_period: u32) -> u32;
            }
            let _ = timeBeginPeriod(1);
        }
        Self
    }
}

impl Drop for HighResTimerGuard {
    fn drop(&mut self) {
        #[cfg(target_os = "windows")]
        unsafe {
            #[link(name = "winmm")]
            extern "system" {
                fn timeEndPeriod(u_period: u32) -> u32;
            }
            let _ = timeEndPeriod(1);
        }
    }
}

/// User-facing status/warning/error event emitted by `HostEngine` for toast notifications.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HostEvent {
    pub id: u64,
    pub kind: String,
    pub message: String,
}

fn now_us(origin: Instant) -> u64 {
    origin.elapsed().as_micros() as u64
}

fn write_control_msg(stream: &mut TcpStream, msg: &ControlMessage) -> std::io::Result<()> {
    let mut line = serde_json::to_string(msg).unwrap_or_default();
    line.push('\n');
    stream.write_all(line.as_bytes())?;
    stream.flush()
}

/// Snapshot of one connected microphone channel for the Host UI.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClientSnapshot {
    pub client_id: u8,
    pub name: String,
    pub remote_ip: String,
    pub volume: f32,
    pub muted: bool,
    pub remote_muted: bool,
    pub ptt_mode: bool,
    pub gate_threshold_db: f32,
    pub gate_open: bool,
    pub peak: f32,
    pub rms: f32,
    pub rtt_ms: f32,
    pub packets_received: u64,
    pub packets_lost: u64,
    pub recent_loss_pct: f32,
    pub resync_count: u64,
}

/// Complete Host runtime state snapshot polled by the Host UI.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HostSnapshot {
    pub running: bool,
    pub host_ip: String,
    pub control_port: u16,
    pub audio_port: u16,
    pub mdns_service_type: String,
    pub sample_rate_hz: u32,
    pub frame_samples_5ms: usize,
    pub active_codec: CodecKind,
    pub jitter_preset: JitterPreset,
    pub echo_cancel: bool,
    pub output_device_name: String,
    pub output_buffer_ms: f32,
    pub output_ring_ms: f32,
    pub audio_error: Option<String>,
    pub network_error: Option<String>,
    pub mdns_warning: Option<String>,
    pub pin_enabled: bool,
    pub pin: Option<String>,
    pub pairing_uri: String,
    pub qr_svg: String,
    pub master_gain: f32,
    pub reverb_wet: f32,
    pub master_muted: bool,
    pub master_peak: f32,
    pub limiter_gr: f32,
    pub clients: Vec<ClientSnapshot>,
    pub recent_events: Vec<HostEvent>,
}

struct ClientSlot {
    client_id: u8,
    name: String,
    remote_ip: String,
    strip: ChannelStrip,
    echo_suppressor: EchoSuppressor,
    last_sample: f32,
    was_missing: bool,
    jitter: JitterBuffer,
    opus: Option<OpusCodec>,
    gate_threshold_db: f32,
    remote_muted: bool,
    ptt_mode: bool,
    peak: f32,
    rms: f32,
    gate_open: bool,
    rtt_ms: f32,
    packets_received: u64,
    last_seen: Instant,
    last_loss_warn: Option<Instant>,
    ctrl_tx: mpsc::Sender<ControlMessage>,
}

struct HostSharedState {
    host_ip: IpAddr,
    control_port: u16,
    audio_port: u16,
    active_codec: CodecKind,
    jitter_preset: JitterPreset,
    echo_cancel: bool,
    speaker_rms_hist: [f32; 40],
    speaker_rms_idx: usize,
    pin: Option<String>,
    cached_pairing_uri: String,
    cached_qr_svg: String,
    master: MasterBus,
    master_peak: f32,
    output_device_name: String,
    output_period_frames: u32,
    output_buffer_ms: f32,
    output_ring_ms: f32,
    audio_error: Option<String>,
    network_error: Option<String>,
    mdns_warning: Option<String>,
    clients: HashMap<u8, ClientSlot>,
    events: VecDeque<HostEvent>,
    next_event_id: u64,
    next_client_id: u8,
    origin: Instant,
}

impl HostSharedState {
    fn refresh_pairing_qr(&mut self) {
        let pairing = PairingUri::new(self.host_ip, self.control_port, self.pin.clone());
        self.cached_pairing_uri = pairing.to_uri();
        self.cached_qr_svg = render_pairing_qr_svg(&pairing).unwrap_or_default();
    }

    fn push_event(&mut self, kind: &str, message: impl Into<String>) {
        let id = self.next_event_id;
        self.next_event_id += 1;
        self.events.push_back(HostEvent {
            id,
            kind: kind.to_string(),
            message: message.into(),
        });
        while self.events.len() > MAX_HOST_EVENTS {
            self.events.pop_front();
        }
    }
    fn alloc_client_id(&mut self) -> Option<u8> {
        for _ in 0..MAX_CLIENTS {
            let id = self.next_client_id;
            self.next_client_id = if self.next_client_id >= MAX_CLIENTS {
                1
            } else {
                self.next_client_id + 1
            };
            if !self.clients.contains_key(&id) {
                return Some(id);
            }
        }
        None
    }
}

/// Configuration options for starting a `HostEngine`.
#[derive(Debug, Clone)]
pub struct HostStartConfig {
    pub display_name: String,
    pub control_port: u16,
    pub audio_port: u16,
    pub output_device_id: Option<String>,
    pub enable_audio_output: bool,
    pub enable_mdns: bool,
}

impl Default for HostStartConfig {
    fn default() -> Self {
        Self {
            display_name: "Kantair Host".to_string(),
            control_port: DEFAULT_CONTROL_PORT,
            audio_port: DEFAULT_AUDIO_PORT,
            output_device_id: None,
            enable_audio_output: true,
            enable_mdns: true,
        }
    }
}

/// Multi-mic Kantair Host mixing & networking engine.
pub struct HostEngine {
    shared: Arc<Mutex<HostSharedState>>,
    running: Arc<AtomicBool>,
    out_stream: Mutex<Option<AudioOutputStream>>,
    out_producer: Arc<Mutex<Option<ringbuf::HeapProd<f32>>>>,
    mdns: Mutex<Option<MdnsAdvertiser>>,
    threads: Mutex<Vec<JoinHandle<()>>>,
}

impl HostEngine {
    pub fn new(host_ip: IpAddr, control_port: u16, audio_port: u16) -> Self {
        let mut shared = HostSharedState {
            host_ip,
            control_port,
            audio_port,
            active_codec: CodecKind::Pcm16,
            jitter_preset: JitterPreset::Balanced,
            echo_cancel: true,
            speaker_rms_hist: [0.0; 40],
            speaker_rms_idx: 0,
            pin: None,
            cached_pairing_uri: String::new(),
            cached_qr_svg: String::new(),
            master: MasterBus::new(SAMPLE_RATE_HZ as f32),
            master_peak: 0.0,
            output_device_name: "Not started".to_string(),
            output_period_frames: FRAME_SAMPLES_5MS as u32,
            output_buffer_ms: 0.0,
            output_ring_ms: 0.0,
            audio_error: None,
            network_error: None,
            mdns_warning: None,
            clients: HashMap::new(),
            events: VecDeque::new(),
            next_event_id: 1,
            next_client_id: 1,
            origin: Instant::now(),
        };
        shared.refresh_pairing_qr();
        Self {
            shared: Arc::new(Mutex::new(shared)),
            running: Arc::new(AtomicBool::new(false)),
            out_stream: Mutex::new(None),
            out_producer: Arc::new(Mutex::new(None)),
            mdns: Mutex::new(None),
            threads: Mutex::new(Vec::new()),
        }
    }

    pub fn start_default() -> Result<Self, String> {
        let ip = detect_lan_ipv4();
        let engine = Self::new(ip, DEFAULT_CONTROL_PORT, DEFAULT_AUDIO_PORT);
        engine.start(HostStartConfig::default())?;
        Ok(engine)
    }

    pub fn start(&self, cfg: HostStartConfig) -> Result<(), String> {
        if self.running.swap(true, Ordering::SeqCst) {
            return Ok(());
        }

        let ctrl_listener = match TcpListener::bind(("0.0.0.0", cfg.control_port)) {
            Ok(l) => l,
            Err(e) => {
                let msg = format!(
                    "Could not bind TCP control port {} ({e}). Another Kantair Host instance may already be running.",
                    cfg.control_port
                );
                self.running.store(false, Ordering::SeqCst);
                if let Ok(mut st) = self.shared.lock() {
                    st.network_error = Some(msg.clone());
                    st.push_event("error", msg.clone());
                }
                return Err(msg);
            }
        };
        if let Err(e) = ctrl_listener.set_nonblocking(true) {
            let msg = format!("control TCP nonblocking failed: {e}");
            self.running.store(false, Ordering::SeqCst);
            if let Ok(mut st) = self.shared.lock() {
                st.network_error = Some(msg.clone());
                st.push_event("error", msg.clone());
            }
            return Err(msg);
        }
        let actual_ctrl_port = ctrl_listener
            .local_addr()
            .map(|a| a.port())
            .unwrap_or(cfg.control_port);

        let audio_sock = match UdpSocket::bind(("0.0.0.0", cfg.audio_port)) {
            Ok(s) => s,
            Err(e) => {
                let msg = format!(
                    "Could not bind UDP audio port {} ({e}). Another Kantair Host instance may already be running.",
                    cfg.audio_port
                );
                self.running.store(false, Ordering::SeqCst);
                if let Ok(mut st) = self.shared.lock() {
                    st.network_error = Some(msg.clone());
                    st.push_event("error", msg.clone());
                }
                return Err(msg);
            }
        };
        if let Err(e) = audio_sock.set_read_timeout(Some(Duration::from_millis(5))) {
            let msg = format!("audio UDP timeout failed: {e}");
            self.running.store(false, Ordering::SeqCst);
            if let Ok(mut st) = self.shared.lock() {
                st.network_error = Some(msg.clone());
                st.push_event("error", msg.clone());
            }
            return Err(msg);
        }
        let actual_audio_port = audio_sock
            .local_addr()
            .map(|a| a.port())
            .unwrap_or(cfg.audio_port);

        {
            let mut st = self.shared.lock().unwrap();
            st.control_port = actual_ctrl_port;
            st.audio_port = actual_audio_port;
            st.network_error = None;
            st.refresh_pairing_qr();
        }

        if cfg.enable_audio_output {
            let shared_err = Arc::clone(&self.shared);
            let on_err = Arc::new(move |err: String| {
                if let Ok(mut st) = shared_err.lock() {
                    st.audio_error = Some(err.clone());
                    st.push_event("error", err);
                }
            });
            match AudioOutputStream::start(cfg.output_device_id.as_deref(), on_err) {
                Ok((stream, prod)) => {
                    if let Ok(mut st) = self.shared.lock() {
                        st.output_device_name = stream.device_name.clone();
                        st.output_period_frames = stream.period_frames;
                        st.output_buffer_ms = stream.buffer_ms;
                        st.output_ring_ms = 0.0;
                        st.audio_error = None;
                    }
                    *self.out_stream.lock().unwrap() = Some(stream);
                    *self.out_producer.lock().unwrap() = Some(prod);
                }
                Err(err) => {
                    if let Ok(mut st) = self.shared.lock() {
                        st.output_device_name = "Unavailable".to_string();
                        st.output_buffer_ms = 0.0;
                        st.audio_error = Some(err.clone());
                        st.push_event("error", format!("Audio output failed: {err}"));
                    }
                }
            }
        } else {
            let mut st = self.shared.lock().unwrap();
            st.output_device_name = "Headless Mixer".to_string();
            st.output_buffer_ms = 0.0;
            st.audio_error = None;
        }

        if cfg.enable_mdns {
            let (ip, pin_req) = {
                let st = self.shared.lock().unwrap();
                (st.host_ip, st.pin.is_some())
            };
            match MdnsAdvertiser::start(
                &cfg.display_name,
                ip,
                actual_ctrl_port,
                actual_audio_port,
                pin_req,
            ) {
                Ok(adv) => {
                    *self.mdns.lock().unwrap() = Some(adv);
                    if let Ok(mut st) = self.shared.lock() {
                        st.mdns_warning = None;
                    }
                }
                Err(err) => {
                    if let Ok(mut st) = self.shared.lock() {
                        let msg = format!(
                            "Auto-discovery (mDNS) could not start ({err}). Phones can still connect via QR code or IP."
                        );
                        st.mdns_warning = Some(msg.clone());
                        st.push_event("warning", msg);
                    }
                }
            }
        }

        let mut threads = self.threads.lock().unwrap();

        // Thread 1: TCP Control Listener (Hello / Welcome / Ping / ClientUpdate / Goodbye)
        let running_ctrl = Arc::clone(&self.running);
        let shared_ctrl = Arc::clone(&self.shared);
        threads.push(
            thread::Builder::new()
                .name("kantair-host-ctrl".to_string())
                .spawn(move || {
                    while running_ctrl.load(Ordering::Relaxed) {
                        match ctrl_listener.accept() {
                            Ok((stream, addr)) => {
                                let shared_conn = Arc::clone(&shared_ctrl);
                                let running_conn = Arc::clone(&running_ctrl);
                                let _ = thread::Builder::new()
                                    .name(format!("kantair-client-{addr}"))
                                    .spawn(move || {
                                        handle_client_control(stream, addr, shared_conn, running_conn);
                                    });
                            }
                            Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                                thread::sleep(Duration::from_millis(25));
                            }
                            Err(_) => {
                                thread::sleep(Duration::from_millis(50));
                            }
                        }
                    }
                })
                .map_err(|e| format!("spawn host ctrl thread: {e}"))?,
        );

        // Thread 2: UDP Audio Receiver + Decoder into per-client jitter buffers
        let running_rx = Arc::clone(&self.running);
        let shared_rx = Arc::clone(&self.shared);
        threads.push(
            thread::Builder::new()
                .name("kantair-host-udp-rx".to_string())
                .spawn(move || {
                    let mut pkt = [0u8; MAX_PACKET_LEN];
                    let mut pcm_dec = Pcm16Codec::new();
                    let mut decoded = [0.0f32; FRAME_SAMPLES_5MS * 2];
                    while running_rx.load(Ordering::Relaxed) {
                        match audio_sock.recv_from(&mut pkt) {
                            Ok((len, _src)) => {
                                if let Ok((hdr, payload)) = decode_packet(&pkt[..len]) {
                                    let mut st = match shared_rx.lock() {
                                        Ok(g) => g,
                                        Err(_) => continue,
                                    };
                                    if let Some(slot) = st.clients.get_mut(&hdr.client_id) {
                                        slot.last_seen = Instant::now();
                                        slot.remote_muted = hdr.flags.muted;
                                        slot.packets_received += 1;

                                        let n = if hdr.flags.muted || hdr.flags.silence {
                                            decoded[..FRAME_SAMPLES_5MS].fill(0.0);
                                            FRAME_SAMPLES_5MS
                                        } else {
                                            match hdr.codec {
                                                CodecKind::Pcm16 => {
                                                    pcm_dec.decode(payload, &mut decoded).unwrap_or(0)
                                                }
                                                CodecKind::Opus => {
                                                    if slot.opus.is_none() {
                                                        slot.opus = OpusCodec::new(
                                                            SAMPLE_RATE_HZ,
                                                            FRAME_SAMPLES_5MS,
                                                        )
                                                        .ok();
                                                    }
                                                    slot.opus
                                                        .as_mut()
                                                        .and_then(|c| c.decode(payload, &mut decoded).ok())
                                                        .unwrap_or(0)
                                                }
                                            }
                                        };
                                        if n > 0 {
                                            slot.jitter.push(hdr.seq_num, &decoded[..n]);
                                        }
                                    }
                                }
                            }
                            Err(ref e)
                                if e.kind() == std::io::ErrorKind::WouldBlock
                                    || e.kind() == std::io::ErrorKind::TimedOut => {}
                            Err(_) => thread::sleep(Duration::from_millis(2)),
                        }
                    }
                })
                .map_err(|e| format!("spawn host udp-rx thread: {e}"))?,
        );

        // Thread 3: 5 ms Real-Time Mixer + Karaoke Essentials DSP loop
        let running_mix = Arc::clone(&self.running);
        let shared_mix = Arc::clone(&self.shared);
        let out_prod_slot = Arc::clone(&self.out_producer);
        threads.push(
            thread::Builder::new()
                .name("kantair-host-mixer".to_string())
                .spawn(move || {
                    let _timer = HighResTimerGuard::acquire();
                    let mut prod = out_prod_slot.lock().ok().and_then(|mut g| g.take());
                    let frame_dur = Duration::from_millis(5);
                    let mut next_tick = Instant::now() + frame_dur;
                    let mut mix_buf = [0.0f32; FRAME_SAMPLES_5MS];
                    let mut ch_buf = [0.0f32; FRAME_SAMPLES_5MS];

                    while running_mix.load(Ordering::Relaxed) {
                        // Pick up a replacement output producer seamlessly if output device changed.
                        if let Ok(mut slot) = out_prod_slot.try_lock() {
                            if let Some(new_prod) = slot.take() {
                                prod = Some(new_prod);
                            }
                        }

                        // Catch up at most 3 frames if the OS briefly stalled the mixer thread.
                        let mut ticks = 0u8;
                        while Instant::now() >= next_tick && ticks < 3 {
                            mix_buf.fill(0.0);
                            let mut loss_warnings: Vec<String> = Vec::new();
                            let mut timed_out: Vec<String> = Vec::new();
                            {
                                if let Ok(mut st) = shared_mix.lock() {
                                    let now = Instant::now();
                                    let stale_ids: Vec<u8> = st
                                        .clients
                                        .values()
                                        .filter(|c| now.duration_since(c.last_seen) >= Duration::from_secs(12))
                                        .map(|c| c.client_id)
                                        .collect();
                                    for cid in stale_ids {
                                        if let Some(removed) = st.clients.remove(&cid) {
                                            timed_out.push(removed.name);
                                        }
                                    }

                                    let active_codec = st.active_codec;
                                    let mut speaker_ref_rms = 0.0f32;
                                    let hist_len = st.speaker_rms_hist.len();
                                    let write_idx = st.speaker_rms_idx;
                                    for d in 4..=32 {
                                        let idx = (write_idx + hist_len - d) % hist_len;
                                        let v = st.speaker_rms_hist[idx];
                                        if v > speaker_ref_rms {
                                            speaker_ref_rms = v;
                                        }
                                    }
                                    for slot in st.clients.values_mut() {
                                        let delivered = slot.jitter.pop(&mut ch_buf);
                                        if slot.remote_muted {
                                            ch_buf.fill(0.0);
                                            slot.last_sample = 0.0;
                                            slot.was_missing = false;
                                        } else if !delivered {
                                            if slot.packets_received > 0
                                                && active_codec == CodecKind::Opus
                                                && slot.opus.is_some()
                                            {
                                                if let Some(opus) = slot.opus.as_mut() {
                                                    let _ = opus.decode_plc(&mut ch_buf);
                                                }
                                            } else {
                                                // Smooth fade-down to prevent hard-cut clicks/crackles on PCM loss.
                                                let fade = 48usize.min(ch_buf.len());
                                                for (i, sample) in ch_buf[..fade].iter_mut().enumerate() {
                                                    *sample = slot.last_sample
                                                        * (1.0 - (i as f32 + 1.0) / (fade as f32));
                                                }
                                                ch_buf[fade..].fill(0.0);
                                            }
                                            slot.was_missing = true;
                                            slot.last_sample = *ch_buf.last().unwrap_or(&0.0);
                                        } else {
                                            if slot.was_missing {
                                                let fade = 24usize.min(ch_buf.len());
                                                for (i, sample) in ch_buf[..fade].iter_mut().enumerate() {
                                                    let a = (i as f32 + 1.0) / (fade as f32 + 1.0);
                                                    *sample = slot.last_sample * (1.0 - a) + *sample * a;
                                                }
                                                slot.was_missing = false;
                                            }
                                            slot.last_sample = *ch_buf.last().unwrap_or(&0.0);
                                        }
                                        slot.echo_suppressor.process_frame(&mut ch_buf, speaker_ref_rms);
                                        let meter = slot.strip.process_frame(&mut ch_buf);
                                        slot.peak = meter.peak;
                                        slot.rms = meter.rms;
                                        slot.gate_open = meter.gate_open;
                                        for (dst, src) in mix_buf.iter_mut().zip(ch_buf.iter()) {
                                            *dst += *src;
                                        }

                                        let jstats = slot.jitter.stats();
                                        if slot.packets_received >= 100 && jstats.recent_loss_pct >= 8.0 {
                                            let due = slot
                                                .last_loss_warn
                                                .map(|t| now.duration_since(t) >= Duration::from_secs(20))
                                                .unwrap_or(true);
                                            if due {
                                                slot.last_loss_warn = Some(now);
                                                loss_warnings.push(format!(
                                                    "High packet loss on {} ({:.0}%). Try Opus or Party Wi-Fi.",
                                                    slot.name,
                                                    jstats.recent_loss_pct
                                                ));
                                            }
                                        }
                                    }
                                    let peak = st.master.process_frame(&mut mix_buf);
                                    st.master_peak = peak;
                                    let mix_rms = (mix_buf.iter().map(|s| s * s).sum::<f32>()
                                        / mix_buf.len().max(1) as f32)
                                        .sqrt();
                                    let hist_idx = st.speaker_rms_idx;
                                    st.speaker_rms_hist[hist_idx] = mix_rms;
                                    st.speaker_rms_idx = (hist_idx + 1) % st.speaker_rms_hist.len();
                                    let target_ring_samples = if st.clients.is_empty() {
                                        (st.output_period_frames as usize).max(FRAME_SAMPLES_5MS * 2)
                                    } else {
                                        (st.output_period_frames as usize * 2
                                            + FRAME_SAMPLES_5MS * 2)
                                            .clamp(FRAME_SAMPLES_5MS * 4, FRAME_SAMPLES_5MS * 6)
                                    };
                                    if let Some(p) = prod.as_mut() {
                                        let occ = p.occupied_len();
                                        st.output_ring_ms =
                                            (occ as f32 / SAMPLE_RATE_HZ as f32) * 1000.0;
                                        if occ < target_ring_samples {
                                            let _ = p.push_slice(&mix_buf);
                                        }
                                    }
                                    for name in timed_out {
                                        st.push_event("warning", format!("{name} timed out and disconnected"));
                                    }
                                    for msg in loss_warnings {
                                        st.push_event("warning", msg);
                                    }
                                }
                            }

                            next_tick += frame_dur;
                            ticks += 1;
                        }

                        let now = Instant::now();
                        if next_tick < now {
                            next_tick = now + frame_dur;
                        }
                        if next_tick > now {
                            let rem = next_tick - now;
                            if rem > Duration::from_micros(1500) {
                                thread::sleep(rem - Duration::from_millis(1));
                            } else {
                                thread::yield_now();
                            }
                        }
                    }
                })
                .map_err(|e| format!("spawn host mixer thread: {e}"))?,
        );

        Ok(())
    }

    pub fn stop(&self) {
        self.running.store(false, Ordering::SeqCst);
        *self.mdns.lock().unwrap() = None;
        *self.out_stream.lock().unwrap() = None;
        let handles: Vec<_> = self.threads.lock().unwrap().drain(..).collect();
        for h in handles {
            let _ = h.join();
        }
    }

    pub fn set_output_device(&self, device_id: Option<String>) -> Result<(), String> {
        let shared_err = Arc::clone(&self.shared);
        let on_err = Arc::new(move |err: String| {
            if let Ok(mut st) = shared_err.lock() {
                st.audio_error = Some(err.clone());
                st.push_event("error", err);
            }
        });
        let (stream, prod) = AudioOutputStream::start(device_id.as_deref(), on_err).map_err(|err| {
            if let Ok(mut st) = self.shared.lock() {
                st.audio_error = Some(err.clone());
                st.push_event("error", err.clone());
            }
            err
        })?;
        let name = stream.device_name.clone();
        let period_frames = stream.period_frames;
        let buffer_ms = stream.buffer_ms;
        *self.out_stream.lock().unwrap() = Some(stream);
        *self.out_producer.lock().unwrap() = Some(prod);
        if let Ok(mut st) = self.shared.lock() {
            st.output_device_name = name.clone();
            st.output_period_frames = period_frames;
            st.output_buffer_ms = buffer_ms;
            st.output_ring_ms = 0.0;
            st.audio_error = None;
            st.push_event("info", format!("Output switched to {name}"));
        }
        Ok(())
    }

    pub fn set_codec(&self, codec: CodecKind) {
        if let Ok(mut st) = self.shared.lock() {
            st.active_codec = codec;
            for slot in st.clients.values() {
                let _ = slot.ctrl_tx.send(ControlMessage::SetCodec { codec });
            }
        }
    }

    pub fn set_jitter_preset(&self, preset: JitterPreset) {
        if let Ok(mut st) = self.shared.lock() {
            st.jitter_preset = preset;
            let frames = preset.target_frames();
            for slot in st.clients.values_mut() {
                slot.jitter.set_target_frames(frames);
            }
        }
    }

    pub fn set_room_pin(&self, pin: Option<String>) -> Result<Option<String>, String> {
        let normalized = match pin {
            Some(p) if !p.trim().is_empty() => {
                let p = p.trim().to_string();
                if p.len() != 4 || !p.bytes().all(|b| b.is_ascii_digit()) {
                    return Err("Room PIN must be exactly 4 digits".to_string());
                }
                Some(p)
            }
            _ => None,
        };
        if let Ok(mut st) = self.shared.lock() {
            st.pin = normalized.clone();
            st.refresh_pairing_qr();
        }
        Ok(normalized)
    }

    pub fn set_channel_params(
        &self,
        client_id: u8,
        volume: f32,
        muted: bool,
        gate_threshold_db: f32,
    ) -> Result<(), String> {
        let mut st = self.shared.lock().map_err(|_| "state lock poisoned".to_string())?;
        let slot = st
            .clients
            .get_mut(&client_id)
            .ok_or_else(|| format!("client {client_id} not connected"))?;
        slot.strip.volume = volume.clamp(0.0, 2.0);
        slot.strip.muted = muted;
        slot.gate_threshold_db = gate_threshold_db.clamp(-70.0, -6.0);
        slot.strip.gate.set_threshold_db(slot.gate_threshold_db);
        Ok(())
    }

    pub fn kick_client(&self, client_id: u8) {
        if let Ok(mut st) = self.shared.lock() {
            if let Some(slot) = st.clients.remove(&client_id) {
                let _ = slot.ctrl_tx.send(ControlMessage::Kicked {
                    reason: "You were removed from this session by the Host.".to_string(),
                });
                st.push_event("info", format!("Removed {} from room", slot.name));
            }
        }
    }

    pub fn set_master_params(&self, master_gain: f32, reverb_wet: f32, muted: bool) {
        if let Ok(mut st) = self.shared.lock() {
            st.master.master_gain = master_gain.clamp(0.0, 2.0);
            st.master.reverb.set_wet_mix(reverb_wet.clamp(0.0, 1.0));
            st.master.muted = muted;
        }
    }

    pub fn set_echo_cancel(&self, enabled: bool) {
        if let Ok(mut st) = self.shared.lock() {
            st.echo_cancel = enabled;
            for slot in st.clients.values_mut() {
                slot.echo_suppressor.enabled = enabled;
            }
        }
    }

    pub fn snapshot(&self) -> HostSnapshot {
        let st = self.shared.lock().unwrap();
        let pairing_uri = st.cached_pairing_uri.clone();
        let qr_svg = st.cached_qr_svg.clone();

        let mut clients: Vec<ClientSnapshot> = st
            .clients
            .values()
            .map(|c| {
                let jstats = c.jitter.stats();
                ClientSnapshot {
                    client_id: c.client_id,
                    name: c.name.clone(),
                    remote_ip: c.remote_ip.clone(),
                    volume: c.strip.volume,
                    muted: c.strip.muted,
                    remote_muted: c.remote_muted,
                    ptt_mode: c.ptt_mode,
                    gate_threshold_db: c.gate_threshold_db,
                    gate_open: c.gate_open,
                    peak: c.peak,
                    rms: c.rms,
                    rtt_ms: c.rtt_ms,
                    packets_received: c.packets_received,
                    packets_lost: jstats.concealed_missing + jstats.dropped_late,
                    recent_loss_pct: jstats.recent_loss_pct,
                    resync_count: jstats.resync_count,
                }
            })
            .collect();
        clients.sort_by_key(|c| c.client_id);

        HostSnapshot {
            running: self.running.load(Ordering::Relaxed),
            host_ip: st.host_ip.to_string(),
            control_port: st.control_port,
            audio_port: st.audio_port,
            mdns_service_type: MDNS_SERVICE_TYPE.to_string(),
            sample_rate_hz: SAMPLE_RATE_HZ,
            frame_samples_5ms: FRAME_SAMPLES_5MS,
            active_codec: st.active_codec,
            jitter_preset: st.jitter_preset,
            echo_cancel: st.echo_cancel,
            output_device_name: st.output_device_name.clone(),
            output_buffer_ms: st.output_buffer_ms,
            output_ring_ms: st.output_ring_ms,
            audio_error: st.audio_error.clone(),
            network_error: st.network_error.clone(),
            mdns_warning: st.mdns_warning.clone(),
            pin_enabled: st.pin.is_some(),
            pin: st.pin.clone(),
            pairing_uri,
            qr_svg,
            master_gain: st.master.master_gain,
            reverb_wet: st.master.reverb.wet_mix(),
            master_muted: st.master.muted,
            master_peak: st.master_peak,
            limiter_gr: st.master.limiter.gain_reduction(),
            clients,
            recent_events: st.events.iter().cloned().collect(),
        }
    }
}

impl Drop for HostEngine {
    fn drop(&mut self) {
        self.stop();
    }
}

fn handle_client_control(
    mut stream: TcpStream,
    addr: SocketAddr,
    shared: Arc<Mutex<HostSharedState>>,
    running: Arc<AtomicBool>,
) {
    // Accepted sockets may inherit non-blocking mode from the listener on Windows/Unix.
    let _ = stream.set_nonblocking(false);
    // Short read timeout lets us check outgoing kick/control notifications promptly.
    let _ = stream.set_read_timeout(Some(Duration::from_millis(120)));
    let _ = stream.set_nodelay(true);
    let read_stream = match stream.try_clone() {
        Ok(s) => s,
        Err(_) => return,
    };
    let mut reader = BufReader::new(read_stream);
    let mut line = String::new();
    let mut assigned_id: Option<u8> = None;
    let mut ctrl_rx: Option<mpsc::Receiver<ControlMessage>> = None;
    let mut last_activity = Instant::now();

    while running.load(Ordering::Relaxed) {
        if let Some(rx) = ctrl_rx.as_ref() {
            while let Ok(out_msg) = rx.try_recv() {
                let is_kick = matches!(out_msg, ControlMessage::Kicked { .. });
                let _ = write_control_msg(&mut stream, &out_msg);
                if is_kick {
                    return;
                }
            }
        }

        if last_activity.elapsed() >= Duration::from_secs(15) {
            break;
        }

        line.clear();
        match reader.read_line(&mut line) {
            Ok(0) => break,
            Ok(_) => {
                last_activity = Instant::now();
                let msg: ControlMessage = match serde_json::from_str(line.trim()) {
                    Ok(m) => m,
                    Err(_) => continue,
                };
                match msg {
                    ControlMessage::Hello {
                        client_name,
                        pin,
                        preferred_codec,
                    } => {
                        let (tx, rx) = mpsc::channel();
                        let (welcome, rejected) = {
                            let mut st = shared.lock().unwrap();
                            if let Some(required) = st.pin.as_deref() {
                                if pin.as_deref() != Some(required) {
                                    (None, Some("Invalid Room PIN".to_string()))
                                } else {
                                    register_slot(&mut st, client_name, addr, preferred_codec, tx)
                                }
                            } else {
                                register_slot(&mut st, client_name, addr, preferred_codec, tx)
                            }
                        };
                        if let Some(reason) = rejected {
                            let _ = write_control_msg(&mut stream, &ControlMessage::Rejected { reason });
                            break;
                        }
                        if let Some((cid, resp)) = welcome {
                            assigned_id = Some(cid);
                            ctrl_rx = Some(rx);
                            let _ = write_control_msg(&mut stream, &resp);
                        }
                    }
                    ControlMessage::Ping { client_id, sent_us } => {
                        let host_us = {
                            let mut st = shared.lock().unwrap();
                            let t = now_us(st.origin);
                            if let Some(slot) = st.clients.get_mut(&client_id) {
                                slot.last_seen = Instant::now();
                            }
                            t
                        };
                        let _ = write_control_msg(
                            &mut stream,
                            &ControlMessage::Pong {
                                client_id,
                                sent_us,
                                host_us,
                            },
                        );
                    }
                    ControlMessage::ClientUpdate {
                        client_id,
                        input_gain_db,
                        muted,
                        ptt_mode,
                        rtt_ms,
                    } => {
                        if let Ok(mut st) = shared.lock() {
                            if let Some(slot) = st.clients.get_mut(&client_id) {
                                slot.last_seen = Instant::now();
                                slot.strip.input_gain = db_to_linear(input_gain_db.clamp(-12.0, 18.0));
                                slot.remote_muted = muted;
                                slot.ptt_mode = ptt_mode;
                                if let Some(rtt) = rtt_ms.filter(|v| v.is_finite() && *v >= 0.0) {
                                    slot.rtt_ms = rtt;
                                }
                            }
                        }
                    }
                    ControlMessage::Goodbye { client_id } => {
                        if let Ok(mut st) = shared.lock() {
                            if let Some(removed) = st.clients.remove(&client_id) {
                                st.push_event("info", format!("{} disconnected", removed.name));
                            }
                        }
                        return;
                    }
                    _ => {}
                }
            }
            Err(ref e)
                if e.kind() == std::io::ErrorKind::WouldBlock
                    || e.kind() == std::io::ErrorKind::TimedOut => {}
            Err(_) => break,
        }
    }

    if let Some(cid) = assigned_id {
        if let Ok(mut st) = shared.lock() {
            if let Some(removed) = st.clients.remove(&cid) {
                st.push_event("info", format!("{} disconnected", removed.name));
            }
        }
    }
}

fn register_slot(
    st: &mut HostSharedState,
    client_name: String,
    addr: SocketAddr,
    _preferred_codec: CodecKind,
    ctrl_tx: mpsc::Sender<ControlMessage>,
) -> (Option<(u8, ControlMessage)>, Option<String>) {
    let Some(client_id) = st.alloc_client_id() else {
        return (None, Some("Room is full (max 8 mics)".to_string()));
    };
    let clean_name = client_name.trim();
    let display_name = if clean_name.is_empty() {
        format!("Mic {client_id}")
    } else {
        clean_name.chars().take(28).collect()
    };
    let slot = ClientSlot {
        client_id,
        name: display_name.clone(),
        remote_ip: addr.ip().to_string(),
        strip: ChannelStrip::new(SAMPLE_RATE_HZ as f32),
        echo_suppressor: {
            let mut aec = EchoSuppressor::new(SAMPLE_RATE_HZ as f32);
            aec.enabled = st.echo_cancel;
            aec
        },
        last_sample: 0.0,
        was_missing: false,
        jitter: JitterBuffer::new(16, FRAME_SAMPLES_5MS, st.jitter_preset.target_frames()),
        opus: None,
        gate_threshold_db: -42.0,
        remote_muted: false,
        ptt_mode: false,
        peak: 0.0,
        rms: 0.0,
        gate_open: false,
        rtt_ms: 0.0,
        packets_received: 0,
        last_seen: Instant::now(),
        last_loss_warn: None,
        ctrl_tx,
    };
    let active_codec = st.active_codec;
    let audio_port = st.audio_port;
    st.clients.insert(client_id, slot);
    st.push_event("success", format!("{display_name} joined the room"));
    (
        Some((
            client_id,
            ControlMessage::Welcome {
                client_id,
                audio_port,
                active_codec,
                sample_rate_hz: SAMPLE_RATE_HZ,
                frame_samples: FRAME_SAMPLES_5MS,
            },
        )),
        None,
    )
}

/// Connection parameters for `MicEngine::connect`.
#[derive(Debug, Clone)]
pub struct ConnectRequest {
    pub host_ip: String,
    pub control_port: u16,
    pub client_name: String,
    pub pin: Option<String>,
    pub codec: CodecKind,
    pub test_tone: bool,
    pub auto_reconnect: bool,
}

/// Live Mic runtime snapshot polled by the Mic UI.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MicSnapshot {
    pub connected: bool,
    pub status: String,
    pub error: Option<String>,
    pub kicked: bool,
    pub disconnect_reason: Option<String>,
    pub reconnect_attempt: u32,
    pub host_ip: Option<String>,
    pub client_id: Option<u8>,
    pub active_codec: CodecKind,
    pub muted: bool,
    pub ptt_mode: bool,
    pub gain_trim_db: f32,
    pub level: f32,
    pub rtt_ms: f32,
    pub packets_sent: u64,
    pub auto_reconnect: bool,
    pub sample_rate_hz: u32,
    pub frame_samples_5ms: usize,
    pub default_audio_port: u16,
    pub mdns_service_type: String,
    pub input_config: String,
}

struct MicSharedState {
    connected: bool,
    status: String,
    error: Option<String>,
    kicked: bool,
    disconnect_reason: Option<String>,
    reconnect_attempt: u32,
    host_ip: Option<String>,
    client_id: Option<u8>,
    active_codec: CodecKind,
    muted: bool,
    ptt_mode: bool,
    gain_trim_db: f32,
    level: f32,
    rtt_ms: f32,
    packets_sent: u64,
    auto_reconnect: bool,
    input_config: String,
    dirty_update: bool,
}

/// Dedicated Kantair Mic capture & UDP streaming engine.
pub struct MicEngine {
    shared: Arc<Mutex<MicSharedState>>,
    running: Arc<AtomicBool>,
    in_stream: Mutex<Option<AudioInputStream>>,
    threads: Mutex<Vec<JoinHandle<()>>>,
}

impl Default for MicEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl MicEngine {
    pub fn new() -> Self {
        Self {
            shared: Arc::new(Mutex::new(MicSharedState {
                connected: false,
                status: "Ready".to_string(),
                error: None,
                kicked: false,
                disconnect_reason: None,
                reconnect_attempt: 0,
                host_ip: None,
                client_id: None,
                active_codec: CodecKind::Pcm16,
                muted: false,
                ptt_mode: false,
                gain_trim_db: 0.0,
                level: 0.0,
                rtt_ms: 0.0,
                packets_sent: 0,
                auto_reconnect: true,
                input_config: String::new(),
                dirty_update: false,
            })),
            running: Arc::new(AtomicBool::new(false)),
            in_stream: Mutex::new(None),
            threads: Mutex::new(Vec::new()),
        }
    }

    pub fn connect(&self, req: ConnectRequest) -> Result<(), String> {
        self.disconnect();

        let target_ip: IpAddr = req
            .host_ip
            .trim()
            .parse()
            .map_err(|_| format!("invalid host IP: {}", req.host_ip))?;
        let ctrl_addr = SocketAddr::new(target_ip, req.control_port);

        let mut tcp = TcpStream::connect_timeout(&ctrl_addr, Duration::from_secs(4))
            .map_err(|e| format!("could not connect to {ctrl_addr}: {e}"))?;
        let _ = tcp.set_read_timeout(Some(Duration::from_secs(5)));
        let _ = tcp.set_nodelay(true);

        write_control_msg(
            &mut tcp,
            &ControlMessage::Hello {
                client_name: req.client_name.clone(),
                pin: req.pin.clone().filter(|p| !p.trim().is_empty()),
                preferred_codec: req.codec,
            },
        )
        .map_err(|e| format!("handshake send failed: {e}"))?;

        let mut reader = BufReader::new(tcp.try_clone().map_err(|e| e.to_string())?);
        let mut resp_line = String::new();
        reader
            .read_line(&mut resp_line)
            .map_err(|e| format!("handshake read failed: {e}"))?;
        let resp: ControlMessage = serde_json::from_str(resp_line.trim())
            .map_err(|e| format!("invalid host response: {e}"))?;

        let (client_id, audio_port, active_codec) = match resp {
            ControlMessage::Welcome {
                client_id,
                audio_port,
                active_codec,
                ..
            } => (client_id, audio_port, active_codec),
            ControlMessage::Rejected { reason } => {
                if let Ok(mut st) = self.shared.lock() {
                    st.error = Some(reason.clone());
                    st.status = "Rejected".to_string();
                }
                return Err(reason);
            }
            _ => return Err("unexpected handshake response from host".to_string()),
        };

        let udp = UdpSocket::bind("0.0.0.0:0").map_err(|e| format!("udp bind failed: {e}"))?;
        let audio_addr = SocketAddr::new(target_ip, audio_port);
        udp.connect(audio_addr)
            .map_err(|e| format!("udp connect {audio_addr}: {e}"))?;

        // Set up audio capture (or synthetic tone for headless loopback tests).
        let mut audio_warning: Option<String> = None;
        let input_config_str: String;
        let mut cons = if req.test_tone {
            input_config_str = "48000 Hz mono f32 [test]".to_string();
            let rb = HeapRb::<f32>::new(INPUT_RING_SAMPLES);
            let (_prod, c) = rb.split();
            c
        } else {
            let shared_err = Arc::clone(&self.shared);
            let on_err = Arc::new(move |err: String| {
                if let Ok(mut st) = shared_err.lock() {
                    st.error = Some(err);
                }
            });
            match AudioInputStream::start(None, on_err) {
                Ok((stream, c)) => {
                    input_config_str = stream.summary();
                    *self.in_stream.lock().unwrap() = Some(stream);
                    c
                }
                Err(err) => {
                    audio_warning = Some(err);
                    input_config_str = "Unavailable".to_string();
                    let rb = HeapRb::<f32>::new(INPUT_RING_SAMPLES);
                    let (_prod, c) = rb.split();
                    c
                }
            }
        };

        {
            let mut st = self.shared.lock().unwrap();
            st.connected = true;
            st.kicked = false;
            st.disconnect_reason = None;
            st.reconnect_attempt = 0;
            st.status = if audio_warning.is_some() {
                "Connected (no mic)".to_string()
            } else {
                "Connected".to_string()
            };
            st.error = audio_warning;
            st.host_ip = Some(target_ip.to_string());
            st.client_id = Some(client_id);
            st.active_codec = active_codec;
            st.input_config = input_config_str;
            st.rtt_ms = 0.0;
            st.packets_sent = 0;
            st.auto_reconnect = req.auto_reconnect;
        }
        self.running.store(true, Ordering::SeqCst);

        let mut threads = self.threads.lock().unwrap();
        let origin = Instant::now();
        let shared_client_id = Arc::new(AtomicU8::new(client_id));
        let shared_codec = Arc::new(AtomicU8::new(active_codec as u8));
        let shared_audio_addr = Arc::new(Mutex::new(audio_addr));

        // Thread 1: Control Ping / ClientUpdate / Live SetCodec / Auto-Reconnect loop
        let running_ctrl = Arc::clone(&self.running);
        let shared_ctrl = Arc::clone(&self.shared);
        let ctrl_client_id = Arc::clone(&shared_client_id);
        let ctrl_codec = Arc::clone(&shared_codec);
        let ctrl_audio_addr = Arc::clone(&shared_audio_addr);
        let reconnect_name = req.client_name.clone();
        let reconnect_pin = req.pin.clone();
        let reconnect_codec = req.codec;
        let auto_reconnect = req.auto_reconnect;
        threads.push(
            thread::Builder::new()
                .name("kantair-mic-ctrl".to_string())
                .spawn(move || {
                    let mut tcp = tcp;
                    let mut reader = reader;
                    let mut current_cid = client_id;
                    let mut last_ping = Instant::now() - Duration::from_secs(1);
                    let mut line = String::new();
                    let _ = tcp.set_read_timeout(Some(Duration::from_millis(500)));

                    'outer: while running_ctrl.load(Ordering::Relaxed) {
                        if last_ping.elapsed() >= Duration::from_secs(1) {
                            let ping = ControlMessage::Ping {
                                client_id: current_cid,
                                sent_us: now_us(origin),
                            };
                            if write_control_msg(&mut tcp, &ping).is_err() {
                                if !auto_reconnect || !running_ctrl.load(Ordering::Relaxed) {
                                    break 'outer;
                                }
                                if let Some((new_tcp, new_reader, new_cid, new_audio_port, new_codec)) =
                                    attempt_reconnect(
                                        ctrl_addr,
                                        &reconnect_name,
                                        reconnect_pin.as_deref(),
                                        reconnect_codec,
                                        &running_ctrl,
                                        &shared_ctrl,
                                    )
                                {
                                    tcp = new_tcp;
                                    reader = new_reader;
                                    current_cid = new_cid;
                                    ctrl_client_id.store(new_cid, Ordering::SeqCst);
                                    ctrl_codec.store(new_codec as u8, Ordering::SeqCst);
                                    if let Ok(mut addr_g) = ctrl_audio_addr.lock() {
                                        *addr_g = SocketAddr::new(target_ip, new_audio_port);
                                    }
                                    last_ping = Instant::now() - Duration::from_secs(1);
                                    continue;
                                } else {
                                    break 'outer;
                                }
                            }
                            last_ping = Instant::now();
                        }

                        let update = {
                            let mut st = shared_ctrl.lock().unwrap();
                            if st.dirty_update {
                                st.dirty_update = false;
                                Some(ControlMessage::ClientUpdate {
                                    client_id: current_cid,
                                    input_gain_db: st.gain_trim_db,
                                    muted: st.muted,
                                    ptt_mode: st.ptt_mode,
                                    rtt_ms: if st.rtt_ms > 0.0 {
                                        Some(st.rtt_ms)
                                    } else {
                                        None
                                    },
                                })
                            } else {
                                None
                            }
                        };
                        if let Some(msg) = update {
                            let _ = write_control_msg(&mut tcp, &msg);
                        }

                        line.clear();
                        match reader.read_line(&mut line) {
                            Ok(0) => {
                                if !auto_reconnect || !running_ctrl.load(Ordering::Relaxed) {
                                    break 'outer;
                                }
                                if let Some((new_tcp, new_reader, new_cid, new_audio_port, new_codec)) =
                                    attempt_reconnect(
                                        ctrl_addr,
                                        &reconnect_name,
                                        reconnect_pin.as_deref(),
                                        reconnect_codec,
                                        &running_ctrl,
                                        &shared_ctrl,
                                    )
                                {
                                    tcp = new_tcp;
                                    reader = new_reader;
                                    current_cid = new_cid;
                                    ctrl_client_id.store(new_cid, Ordering::SeqCst);
                                    ctrl_codec.store(new_codec as u8, Ordering::SeqCst);
                                    if let Ok(mut addr_g) = ctrl_audio_addr.lock() {
                                        *addr_g = SocketAddr::new(target_ip, new_audio_port);
                                    }
                                    last_ping = Instant::now() - Duration::from_secs(1);
                                } else {
                                    break 'outer;
                                }
                            }
                            Ok(_) => {
                                match serde_json::from_str::<ControlMessage>(line.trim()) {
                                    Ok(ControlMessage::Pong { sent_us, .. }) => {
                                        let rtt_us = now_us(origin).saturating_sub(sent_us);
                                        let rtt_ms = (rtt_us as f32) / 1000.0;
                                        let sync_msg = {
                                            let mut st = shared_ctrl.lock().unwrap();
                                            st.rtt_ms = rtt_ms;
                                            ControlMessage::ClientUpdate {
                                                client_id: current_cid,
                                                input_gain_db: st.gain_trim_db,
                                                muted: st.muted,
                                                ptt_mode: st.ptt_mode,
                                                rtt_ms: Some(rtt_ms),
                                            }
                                        };
                                        let _ = write_control_msg(&mut tcp, &sync_msg);
                                    }
                                    Ok(ControlMessage::SetCodec { codec }) => {
                                        ctrl_codec.store(codec as u8, Ordering::SeqCst);
                                        if let Ok(mut st) = shared_ctrl.lock() {
                                            st.active_codec = codec;
                                        }
                                    }
                                    Ok(ControlMessage::Kicked { reason }) => {
                                        if let Ok(mut st) = shared_ctrl.lock() {
                                            st.connected = false;
                                            st.kicked = true;
                                            st.disconnect_reason = Some(reason);
                                            st.status = "Removed by Host".to_string();
                                            st.reconnect_attempt = 0;
                                            st.level = 0.0;
                                            st.rtt_ms = 0.0;
                                        }
                                        // Stop UDP TX and prevent auto-reconnect after explicit kick.
                                        running_ctrl.store(false, Ordering::SeqCst);
                                        return;
                                    }
                                    _ => {}
                                }
                            }
                            Err(_) => {}
                        }
                    }
                    let _ = write_control_msg(
                        &mut tcp,
                        &ControlMessage::Goodbye {
                            client_id: current_cid,
                        },
                    );
                    if let Ok(mut st) = shared_ctrl.lock() {
                        if running_ctrl.load(Ordering::Relaxed) {
                            st.connected = false;
                            st.status = "Disconnected".to_string();
                        }
                    }
                })
                .map_err(|e| format!("spawn mic ctrl thread: {e}"))?,
        );

        // Thread 2: 5 ms Capture -> Gain Trim -> Encode -> UDP TX
        let running_tx = Arc::clone(&self.running);
        let shared_tx = Arc::clone(&self.shared);
        let tx_client_id = Arc::clone(&shared_client_id);
        let tx_codec = Arc::clone(&shared_codec);
        let tx_audio_addr = Arc::clone(&shared_audio_addr);
        let test_tone = req.test_tone;
        threads.push(
            thread::Builder::new()
                .name("kantair-mic-udp-tx".to_string())
                .spawn(move || {
                    let _timer = HighResTimerGuard::acquire();
                    let mut pcm_enc = Pcm16Codec::new();
                    let mut opus_enc = if active_codec == CodecKind::Opus {
                        OpusCodec::new(SAMPLE_RATE_HZ, FRAME_SAMPLES_5MS).ok()
                    } else {
                        None
                    };
                    let mut samples = [0.0f32; FRAME_SAMPLES_5MS];
                    let mut payload = [0u8; MAX_PACKET_LEN];
                    let mut pkt = [0u8; MAX_PACKET_LEN];
                    let mut seq_num: u32 = 0;
                    let mut phase = 0.0f32;
                    let mut last_udp_err_at: Option<Instant> = None;
                    let mut had_udp_err = false;
                    let frame_dur = Duration::from_millis(5);
                    let mut next_tick = Instant::now() + frame_dur;

                    while running_tx.load(Ordering::Relaxed) {
                        if test_tone {
                            let now = Instant::now();
                            if next_tick > now {
                                let rem = next_tick - now;
                                if rem > Duration::from_micros(1500) {
                                    thread::sleep(rem - Duration::from_millis(1));
                                } else {
                                    thread::yield_now();
                                }
                            }
                            next_tick += frame_dur;
                            if next_tick < Instant::now() {
                                next_tick = Instant::now() + frame_dur;
                            }
                        } else {
                            // Hardware-clock pacing: wait for one full 5 ms frame from the mic stream.
                            while cons.occupied_len() < FRAME_SAMPLES_5MS {
                                if !running_tx.load(Ordering::Relaxed) {
                                    return;
                                }
                                thread::sleep(Duration::from_millis(1));
                            }
                            // Keep queue under 20 ms without slicing normal 2–3 frame capture bursts.
                            while cons.occupied_len() > FRAME_SAMPLES_5MS * 4 {
                                let _ = cons.skip(FRAME_SAMPLES_5MS);
                            }
                        }

                        let (muted, gain_db) = {
                            let st = shared_tx.lock().unwrap();
                            (st.muted, st.gain_trim_db)
                        };
                        let gain = db_to_linear(gain_db);
                        let mut peak = 0.0f32;

                        if test_tone {
                            for s in &mut samples {
                                let v = (phase * 2.0 * std::f32::consts::PI).sin() * 0.35 * gain;
                                phase += 440.0 / SAMPLE_RATE_HZ as f32;
                                if phase >= 1.0 {
                                    phase -= 1.0;
                                }
                                *s = if muted { 0.0 } else { v };
                                peak = peak.max(s.abs());
                            }
                        } else {
                            let popped = cons.pop_slice(&mut samples);
                            if popped < FRAME_SAMPLES_5MS {
                                samples[popped..].fill(0.0);
                            }
                            for s in &mut samples {
                                *s = if muted { 0.0 } else { *s * gain };
                                peak = peak.max(s.abs());
                            }
                        }

                        let desired_codec = if tx_codec.load(Ordering::Relaxed) == CodecKind::Opus as u8 {
                            if opus_enc.is_none() {
                                opus_enc = OpusCodec::new(SAMPLE_RATE_HZ, FRAME_SAMPLES_5MS).ok();
                            }
                            CodecKind::Opus
                        } else {
                            CodecKind::Pcm16
                        };
                        let codec_used = if desired_codec == CodecKind::Opus && opus_enc.is_some() {
                            CodecKind::Opus
                        } else {
                            CodecKind::Pcm16
                        };
                        let payload_len = match codec_used {
                            CodecKind::Pcm16 => pcm_enc.encode(&samples, &mut payload).unwrap_or(0),
                            CodecKind::Opus => opus_enc
                                .as_mut()
                                .and_then(|c| c.encode(&samples, &mut payload).ok())
                                .unwrap_or(0),
                        };

                        let hdr = AudioPacketHeader {
                            codec: codec_used,
                            flags: PacketFlags {
                                muted,
                                silence: peak < 1e-4,
                            },
                            client_id: tx_client_id.load(Ordering::Relaxed),
                            seq_num,
                            timestamp_us: now_us(origin) as u32,
                        };
                        if let Ok(total) = encode_packet(&hdr, &payload[..payload_len], &mut pkt) {
                            let dest = tx_audio_addr.lock().ok().map(|g| *g);
                            let send_res = if let Some(addr) = dest {
                                udp.send_to(&pkt[..total], addr)
                            } else {
                                udp.send(&pkt[..total])
                            };
                            match send_res {
                                Ok(_) => {
                                    seq_num = seq_num.wrapping_add(1) & kantair_protocol::MAX_SEQ_NUM;
                                    if let Ok(mut st) = shared_tx.lock() {
                                        st.level = peak;
                                        st.packets_sent += 1;
                                        if had_udp_err {
                                            st.error = None;
                                            had_udp_err = false;
                                        }
                                    }
                                }
                                Err(e) => {
                                    let should_log = last_udp_err_at
                                        .map(|t| t.elapsed() >= Duration::from_secs(3))
                                        .unwrap_or(true);
                                    if should_log {
                                        last_udp_err_at = Some(Instant::now());
                                        had_udp_err = true;
                                        if let Ok(mut st) = shared_tx.lock() {
                                            st.error = Some(format!(
                                                "UDP audio send error: {e} (check Wi-Fi connection)"
                                            ));
                                        }
                                    }
                                }
                            }
                        }
                    }
                })
                .map_err(|e| format!("spawn mic udp-tx thread: {e}"))?,
        );

        Ok(())
    }

    pub fn disconnect(&self) {
        self.running.store(false, Ordering::SeqCst);
        *self.in_stream.lock().unwrap() = None;
        let handles: Vec<_> = self.threads.lock().unwrap().drain(..).collect();
        for h in handles {
            let _ = h.join();
        }
        if let Ok(mut st) = self.shared.lock() {
            st.connected = false;
            st.status = "Ready".to_string();
            st.client_id = None;
            st.reconnect_attempt = 0;
            st.level = 0.0;
            st.rtt_ms = 0.0;
        }
    }

    pub fn clear_notice(&self) {
        if let Ok(mut st) = self.shared.lock() {
            st.kicked = false;
            st.disconnect_reason = None;
            st.error = None;
            if !st.connected {
                st.status = "Ready".to_string();
            }
        }
    }

    pub fn set_muted(&self, muted: bool) {
        if let Ok(mut st) = self.shared.lock() {
            st.muted = muted;
            st.dirty_update = true;
        }
    }

    pub fn set_ptt_mode(&self, ptt_mode: bool) {
        if let Ok(mut st) = self.shared.lock() {
            st.ptt_mode = ptt_mode;
            st.dirty_update = true;
        }
    }

    pub fn set_gain_trim_db(&self, gain_db: f32) {
        if let Ok(mut st) = self.shared.lock() {
            st.gain_trim_db = gain_db.clamp(-12.0, 18.0);
            st.dirty_update = true;
        }
    }

    pub fn snapshot(&self) -> MicSnapshot {
        let st = self.shared.lock().unwrap();
        MicSnapshot {
            connected: st.connected,
            status: st.status.clone(),
            error: st.error.clone(),
            kicked: st.kicked,
            disconnect_reason: st.disconnect_reason.clone(),
            reconnect_attempt: st.reconnect_attempt,
            host_ip: st.host_ip.clone(),
            client_id: st.client_id,
            active_codec: st.active_codec,
            muted: st.muted,
            ptt_mode: st.ptt_mode,
            gain_trim_db: st.gain_trim_db,
            level: st.level,
            rtt_ms: st.rtt_ms,
            packets_sent: st.packets_sent,
            auto_reconnect: st.auto_reconnect,
            sample_rate_hz: SAMPLE_RATE_HZ,
            frame_samples_5ms: FRAME_SAMPLES_5MS,
            default_audio_port: DEFAULT_AUDIO_PORT,
            mdns_service_type: MDNS_SERVICE_TYPE.to_string(),
            input_config: st.input_config.clone(),
        }
    }
}

impl Drop for MicEngine {
    fn drop(&mut self) {
        self.disconnect();
    }
}

fn attempt_reconnect(
    ctrl_addr: SocketAddr,
    client_name: &str,
    pin: Option<&str>,
    codec: CodecKind,
    running: &Arc<AtomicBool>,
    shared: &Arc<Mutex<MicSharedState>>,
) -> Option<(TcpStream, BufReader<TcpStream>, u8, u16, CodecKind)> {
    if let Ok(mut st) = shared.lock() {
        st.connected = false;
        st.reconnect_attempt = 0;
        st.status = "Reconnecting…".to_string();
    }

    let mut attempt: u32 = 0;
    while running.load(Ordering::Relaxed) {
        for _ in 0..20 {
            if !running.load(Ordering::Relaxed) {
                return None;
            }
            thread::sleep(Duration::from_millis(100));
        }

        attempt += 1;
        if let Ok(mut st) = shared.lock() {
            st.reconnect_attempt = attempt;
            st.status = format!("Reconnecting (#{attempt})…");
        }

        let mut tcp = match TcpStream::connect_timeout(&ctrl_addr, Duration::from_secs(3)) {
            Ok(s) => s,
            Err(e) => {
                if let Ok(mut st) = shared.lock() {
                    st.error = Some(format!("Reconnect #{attempt} failed: {e}"));
                }
                continue;
            }
        };
        let _ = tcp.set_read_timeout(Some(Duration::from_secs(4)));
        let _ = tcp.set_nodelay(true);

        if let Err(e) = write_control_msg(
            &mut tcp,
            &ControlMessage::Hello {
                client_name: client_name.to_string(),
                pin: pin.filter(|p| !p.trim().is_empty()).map(|p| p.to_string()),
                preferred_codec: codec,
            },
        ) {
            if let Ok(mut st) = shared.lock() {
                st.error = Some(format!("Reconnect #{attempt} handshake send failed: {e}"));
            }
            continue;
        }

        let mut reader = match tcp.try_clone() {
            Ok(s) => BufReader::new(s),
            Err(e) => {
                if let Ok(mut st) = shared.lock() {
                    st.error = Some(format!("Reconnect #{attempt} stream clone failed: {e}"));
                }
                continue;
            }
        };
        let mut line = String::new();
        if let Err(e) = reader.read_line(&mut line) {
            if let Ok(mut st) = shared.lock() {
                st.error = Some(format!("Reconnect #{attempt} response timed out: {e}"));
            }
            continue;
        }
        match serde_json::from_str::<ControlMessage>(line.trim()) {
            Ok(ControlMessage::Welcome {
                client_id,
                audio_port,
                active_codec,
                ..
            }) => {
                let _ = tcp.set_read_timeout(Some(Duration::from_millis(500)));
                if let Ok(mut st) = shared.lock() {
                    st.connected = true;
                    st.status = "Connected".to_string();
                    st.error = None;
                    st.kicked = false;
                    st.disconnect_reason = None;
                    st.reconnect_attempt = 0;
                    st.client_id = Some(client_id);
                    st.active_codec = active_codec;
                    st.dirty_update = true;
                }
                return Some((tcp, reader, client_id, audio_port, active_codec));
            }
            Ok(ControlMessage::Rejected { reason }) => {
                if let Ok(mut st) = shared.lock() {
                    st.connected = false;
                    st.status = "Rejected".to_string();
                    st.error = Some(reason);
                    st.reconnect_attempt = 0;
                }
                return None;
            }
            _ => {}
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::Ipv4Addr;

    fn start_headless_host(codec: CodecKind, pin: Option<String>) -> HostEngine {
        let host = HostEngine::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0, 0);
        let _ = host.set_room_pin(pin).unwrap();
        host.set_codec(codec);
        host.start(HostStartConfig {
            display_name: "Test Host".to_string(),
            control_port: 0,
            audio_port: 0,
            output_device_id: None,
            enable_audio_output: false,
            enable_mdns: false,
        })
        .unwrap();
        host
    }

    #[test]
    fn loopback_pcm16_streams_audio_and_measures_dsp() {
        let host = start_headless_host(CodecKind::Pcm16, None);
        let h_snap = host.snapshot();

        let mic = MicEngine::new();
        mic.connect(ConnectRequest {
            host_ip: "127.0.0.1".to_string(),
            control_port: h_snap.control_port,
            client_name: "Loopback Mic".to_string(),
            pin: None,
            codec: CodecKind::Pcm16,
            test_tone: true,
            auto_reconnect: false,
        })
        .unwrap();

        host.set_jitter_preset(JitterPreset::PartyWifi);
        thread::sleep(Duration::from_millis(260));

        let host_after = host.snapshot();
        let mic_after = mic.snapshot();

        assert_eq!(host_after.jitter_preset, JitterPreset::PartyWifi);
        assert_eq!(host_after.clients.len(), 1);
        assert_eq!(host_after.clients[0].name, "Loopback Mic");
        assert!(host_after.clients[0].packets_received > 10);
        assert!(host_after.clients[0].rtt_ms.is_finite() && host_after.clients[0].rtt_ms >= 0.0);
        assert!(host_after.master_peak > 0.01, "expected audio through DSP bus");
        assert!(mic_after.packets_sent > 10);

        mic.disconnect();
        host.stop();
    }

    #[test]
    fn loopback_opus_and_pin_enforcement() {
        let host = start_headless_host(CodecKind::Opus, Some("4829".to_string()));
        let ctrl_port = host.snapshot().control_port;
        let mic = MicEngine::new();

        let bad_pin = mic.connect(ConnectRequest {
            host_ip: "127.0.0.1".to_string(),
            control_port: ctrl_port,
            client_name: "Intruder".to_string(),
            pin: Some("0000".to_string()),
            codec: CodecKind::Opus,
            test_tone: true,
            auto_reconnect: false,
        });
        assert!(bad_pin.is_err());

        mic.connect(ConnectRequest {
            host_ip: "127.0.0.1".to_string(),
            control_port: ctrl_port,
            client_name: "Opus Singer".to_string(),
            pin: Some("4829".to_string()),
            codec: CodecKind::Opus,
            test_tone: true,
            auto_reconnect: false,
        })
        .unwrap();

        thread::sleep(Duration::from_millis(260));
        let snap = host.snapshot();
        assert_eq!(snap.clients.len(), 1);
        assert_eq!(snap.active_codec, CodecKind::Opus);
        assert!(snap.clients[0].packets_received > 10);
        assert!(snap.master_peak > 0.01, "expected Opus audio through DSP bus");

        mic.disconnect();
        host.stop();
    }

    #[test]
    fn kick_notifies_mic_and_stops_auto_reconnect() {
        let host = start_headless_host(CodecKind::Pcm16, None);
        let ctrl_port = host.snapshot().control_port;
        let mic = MicEngine::new();

        mic.connect(ConnectRequest {
            host_ip: "127.0.0.1".to_string(),
            control_port: ctrl_port,
            client_name: "Kicked Singer".to_string(),
            pin: None,
            codec: CodecKind::Pcm16,
            test_tone: true,
            auto_reconnect: true,
        })
        .unwrap();

        thread::sleep(Duration::from_millis(120));
        let host_snap = host.snapshot();
        assert_eq!(host_snap.clients.len(), 1);
        let cid = host_snap.clients[0].client_id;

        host.kick_client(cid);
        thread::sleep(Duration::from_millis(350));

        let mic_snap = mic.snapshot();
        assert!(mic_snap.kicked, "expected mic to receive kick notification");
        assert!(mic_snap.disconnect_reason.is_some());
        assert!(!mic_snap.connected);
        assert!(host.snapshot().clients.is_empty());

        mic.disconnect();
        host.stop();
    }

    #[test]
    fn live_codec_switch_updates_connected_mic() {
        let host = start_headless_host(CodecKind::Pcm16, None);
        let ctrl_port = host.snapshot().control_port;
        let mic = MicEngine::new();

        mic.connect(ConnectRequest {
            host_ip: "127.0.0.1".to_string(),
            control_port: ctrl_port,
            client_name: "Codec Switcher".to_string(),
            pin: None,
            codec: CodecKind::Pcm16,
            test_tone: true,
            auto_reconnect: false,
        })
        .unwrap();

        thread::sleep(Duration::from_millis(120));
        assert_eq!(mic.snapshot().active_codec, CodecKind::Pcm16);

        host.set_codec(CodecKind::Opus);
        thread::sleep(Duration::from_millis(280));

        assert_eq!(mic.snapshot().active_codec, CodecKind::Opus);
        assert!(host.snapshot().master_peak > 0.01, "expected audio after live switch to Opus");

        mic.disconnect();
        host.stop();
    }
}
