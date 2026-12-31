//! Cross-platform audio stream configuration, device enumeration, and lock-free `cpal` I/O.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{BufferSize, Device, ErrorKind, SampleFormat, Stream, StreamConfig};
use ringbuf::traits::{Consumer, Observer, Producer, Split};
use ringbuf::{HeapCons, HeapProd, HeapRb};
use serde::{Deserialize, Serialize};

/// Callback invoked when the underlying OS audio stream encounters a fatal runtime error
/// (device unplugged, WASAPI invalidated, AAudio disconnected, etc.).
pub type AudioErrorCallback = Arc<dyn Fn(String) + Send + Sync>;

/// Standard Kantair internal sample rate (matches Android AAudio & Windows WASAPI defaults).
pub const SAMPLE_RATE_HZ: u32 = 48_000;
/// 5 ms mono frame at 48 kHz (240 samples = 480 bytes of PCM16).
pub const FRAME_SAMPLES_5MS: usize = 240;
/// Hard cap on Host output ring buffer (8 frames = 40 ms max physical depth).
pub const OUTPUT_RING_SAMPLES: usize = FRAME_SAMPLES_5MS * 8;
/// Hard cap on Mic input ring buffer (8 frames = 40 ms max physical depth).
pub const INPUT_RING_SAMPLES: usize = FRAME_SAMPLES_5MS * 8;

/// Stream format configuration passed across host/mic audio backends.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AudioConfig {
    pub sample_rate_hz: u32,
    pub channels: u16,
    pub frame_samples: usize,
}

impl Default for AudioConfig {
    fn default() -> Self {
        Self {
            sample_rate_hz: SAMPLE_RATE_HZ,
            channels: 1,
            frame_samples: FRAME_SAMPLES_5MS,
        }
    }
}

/// Metadata describing an audio output/input endpoint (e.g., Speakers, HDMI, VB-Cable).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AudioDeviceInfo {
    pub id: String,
    pub name: String,
    pub is_default: bool,
    pub is_virtual: bool,
    pub is_bluetooth: bool,
}

fn is_virtual_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    ["vb-audio", "cable", "virtual", "blackhole", "voicemeeter", "loopback"]
        .iter()
        .any(|needle| lower.contains(needle))
}

fn is_bluetooth_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    ["bluetooth", "airpods", "buds", "hands-free", "headset", "wireless"]
        .iter()
        .any(|needle| lower.contains(needle))
}

fn device_id_string(device: &Device) -> String {
    device
        .id()
        .map(|id| id.to_string())
        .unwrap_or_else(|_| device_name(device))
}

fn device_name(device: &Device) -> String {
    device
        .description()
        .map(|d| d.name().to_string())
        .unwrap_or_else(|_| "Unknown Audio Device".to_string())
}

/// Enumerate active system audio output endpoints (Windows WASAPI / Android AAudio / macOS CoreAudio).
pub fn list_output_devices() -> Vec<AudioDeviceInfo> {
    let host = cpal::default_host();
    let default_id = host.default_output_device().map(|d| device_id_string(&d));
    let mut devices = Vec::new();
    if let Ok(iter) = host.output_devices() {
        for dev in iter {
            let id = device_id_string(&dev);
            let name = device_name(&dev);
            devices.push(AudioDeviceInfo {
                is_default: default_id.as_deref() == Some(id.as_str()),
                is_virtual: is_virtual_name(&name),
                is_bluetooth: is_bluetooth_name(&name),
                id,
                name,
            });
        }
    }
    devices
}

/// Enumerate active system audio input endpoints (microphones).
pub fn list_input_devices() -> Vec<AudioDeviceInfo> {
    let host = cpal::default_host();
    let default_id = host.default_input_device().map(|d| device_id_string(&d));
    let mut devices = Vec::new();
    if let Ok(iter) = host.input_devices() {
        for dev in iter {
            let id = device_id_string(&dev);
            let name = device_name(&dev);
            devices.push(AudioDeviceInfo {
                is_default: default_id.as_deref() == Some(id.as_str()),
                is_virtual: is_virtual_name(&name),
                is_bluetooth: is_bluetooth_name(&name),
                id,
                name,
            });
        }
    }
    devices
}

fn find_output_device(device_id: Option<&str>) -> Result<Device, String> {
    let host = cpal::default_host();
    if let Some(target_id) = device_id {
        if let Ok(iter) = host.output_devices() {
            for dev in iter {
                if device_id_string(&dev) == target_id || device_name(&dev) == target_id {
                    return Ok(dev);
                }
            }
        }
        return Err(format!("output device not found: {target_id}"));
    }
    host.default_output_device()
        .ok_or_else(|| "no default output audio device available".to_string())
}

fn find_input_device(device_id: Option<&str>) -> Result<Device, String> {
    let host = cpal::default_host();
    if let Some(target_id) = device_id {
        if let Ok(iter) = host.input_devices() {
            for dev in iter {
                if device_id_string(&dev) == target_id || device_name(&dev) == target_id {
                    return Ok(dev);
                }
            }
        }
        return Err(format!("input device not found: {target_id}"));
    }
    host.default_input_device()
        .ok_or_else(|| "no default input audio device available".to_string())
}

/// Active low-latency output stream pulling mono 48 kHz `f32` samples from a bounded ring buffer.
pub struct AudioOutputStream {
    _stream: Stream,
    pub device_name: String,
    pub sample_rate_hz: u32,
    pub channels: u16,
    pub period_frames: u32,
    pub buffer_ms: f32,
}

impl AudioOutputStream {
    /// Open the output stream with the lowest stable buffer size and return its paired producer.
    pub fn start(
        device_id: Option<&str>,
        on_error: AudioErrorCallback,
    ) -> Result<(Self, HeapProd<f32>), String> {
        let device = find_output_device(device_id)?;
        let dev_name = device_name(&device);
        let supported = device
            .default_output_config()
            .map_err(|e| format!("default output config failed: {e}"))?;
        let sample_format = supported.sample_format();
        let base_cfg = supported.config();
        let device_rate = base_cfg.sample_rate;

        let fixed_cfg = StreamConfig {
            channels: base_cfg.channels,
            sample_rate: device_rate,
            buffer_size: BufferSize::Fixed(FRAME_SAMPLES_5MS as u32),
        };
        let default_cfg = StreamConfig {
            channels: base_cfg.channels,
            sample_rate: device_rate,
            buffer_size: BufferSize::Default,
        };

        // Try a 5 ms fixed buffer first (WASAPI allocates minimum ~10 ms shared-mode buffer
        // instead of 22–40 ms Default), then fall back to Default if rejected by the driver.
        let candidates = [fixed_cfg, default_cfg];
        let mut last_err = String::new();

        for cfg in candidates {
            let rb = HeapRb::<f32>::new(OUTPUT_RING_SAMPLES);
            let (prod, cons) = rb.split();
            let err_cb = Arc::clone(&on_error);
            let err_fn = move |err: cpal::Error| {
                // Transient xruns and realtime-priority denials are non-fatal for playback.
                if matches!(err.kind(), ErrorKind::Xrun | ErrorKind::RealtimeDenied) {
                    return;
                }
                err_cb(format!("Audio output error: {err}"));
            };

            let built = match sample_format {
                SampleFormat::F32 => build_f32_output(&device, cfg, device_rate, cons, err_fn),
                SampleFormat::I16 => build_i16_output(&device, cfg, device_rate, cons, err_fn),
                other => return Err(format!("unsupported output sample format: {other:?}")),
            };

            match built {
                Ok(stream) => {
                    stream
                        .play()
                        .map_err(|e| format!("output stream play failed: {e}"))?;
                    let period_frames = stream.buffer_size().unwrap_or(FRAME_SAMPLES_5MS as u32);
                    let buffer_ms = (period_frames as f32 / device_rate.max(1) as f32) * 1000.0;
                    return Ok((
                        Self {
                            _stream: stream,
                            device_name: dev_name,
                            sample_rate_hz: device_rate,
                            channels: cfg.channels,
                            period_frames,
                            buffer_ms,
                        },
                        prod,
                    ));
                }
                Err(e) => {
                    last_err = e;
                }
            }
        }

        Err(last_err)
    }
}

fn build_f32_output<E>(
    device: &Device,
    cfg: StreamConfig,
    device_rate: u32,
    mut consumer: HeapCons<f32>,
    err_fn: E,
) -> Result<Stream, String>
where
    E: FnMut(cpal::Error) + Send + 'static,
{
    let channels = cfg.channels as usize;
    let ratio = (SAMPLE_RATE_HZ as f64) / (device_rate.max(1) as f64);
    let mut frac = 0.0f64;
    let mut cur = 0.0f32;
    let mut next = 0.0f32;
    let mut last_sample = 0.0f32;
    let mut xfade_rem = 0usize;

    device
        .build_output_stream(
            cfg,
            move |data: &mut [f32], _| {
                let frames = data.len() / channels.max(1);
                let needed = ((frames as f64) * ratio).ceil() as usize;
                let max_keep = needed + FRAME_SAMPLES_5MS * 3;
                let occ = consumer.occupied_len();
                if occ > max_keep {
                    let target = needed + FRAME_SAMPLES_5MS;
                    let _ = consumer.skip(occ.saturating_sub(target));
                    xfade_rem = 32;
                }

                for frame in data.chunks_mut(channels) {
                    let mut sample = if device_rate == SAMPLE_RATE_HZ {
                        consumer.try_pop().unwrap_or_else(|| last_sample * 0.96)
                    } else {
                        while frac >= 1.0 {
                            cur = next;
                            next = consumer.try_pop().unwrap_or_else(|| next * 0.96);
                            frac -= 1.0;
                        }
                        let out = cur + (next - cur) * (frac as f32);
                        frac += ratio;
                        out
                    };
                    if xfade_rem > 0 {
                        let alpha = (33 - xfade_rem) as f32 / 33.0;
                        sample = last_sample * (1.0 - alpha) + sample * alpha;
                        xfade_rem -= 1;
                    }
                    last_sample = sample;
                    for ch in frame {
                        *ch = sample;
                    }
                }
            },
            err_fn,
            None,
        )
        .map_err(|e| format!("failed to build f32 output stream: {e}"))
}

fn build_i16_output<E>(
    device: &Device,
    cfg: StreamConfig,
    device_rate: u32,
    mut consumer: HeapCons<f32>,
    err_fn: E,
) -> Result<Stream, String>
where
    E: FnMut(cpal::Error) + Send + 'static,
{
    let channels = cfg.channels as usize;
    let ratio = (SAMPLE_RATE_HZ as f64) / (device_rate.max(1) as f64);
    let mut frac = 0.0f64;
    let mut cur = 0.0f32;
    let mut next = 0.0f32;
    let mut last_sample = 0.0f32;
    let mut xfade_rem = 0usize;

    device
        .build_output_stream(
            cfg,
            move |data: &mut [i16], _| {
                let frames = data.len() / channels.max(1);
                let needed = ((frames as f64) * ratio).ceil() as usize;
                let max_keep = needed + FRAME_SAMPLES_5MS * 3;
                let occ = consumer.occupied_len();
                if occ > max_keep {
                    let target = needed + FRAME_SAMPLES_5MS;
                    let _ = consumer.skip(occ.saturating_sub(target));
                    xfade_rem = 32;
                }

                for frame in data.chunks_mut(channels) {
                    let mut sample = if device_rate == SAMPLE_RATE_HZ {
                        consumer.try_pop().unwrap_or_else(|| last_sample * 0.96)
                    } else {
                        while frac >= 1.0 {
                            cur = next;
                            next = consumer.try_pop().unwrap_or_else(|| next * 0.96);
                            frac -= 1.0;
                        }
                        let out = cur + (next - cur) * (frac as f32);
                        frac += ratio;
                        out
                    };
                    if xfade_rem > 0 {
                        let alpha = (33 - xfade_rem) as f32 / 33.0;
                        sample = last_sample * (1.0 - alpha) + sample * alpha;
                        xfade_rem -= 1;
                    }
                    last_sample = sample;
                    let s16 = (sample.clamp(-1.0, 1.0) * i16::MAX as f32).round() as i16;
                    for ch in frame {
                        *ch = s16;
                    }
                }
            },
            err_fn,
            None,
        )
        .map_err(|e| format!("failed to build i16 output stream: {e}"))
}

/// Active low-latency input stream pushing mono 48 kHz `f32` samples into a bounded ring buffer.
pub struct AudioInputStream {
    _stream: Stream,
    pub device_name: String,
    pub sample_rate_hz: u32,
    pub channels: u16,
    low_latency_denied: Arc<AtomicBool>,
    pub config_summary: String,
}

impl AudioInputStream {
    pub fn low_latency(&self) -> bool {
        !self.low_latency_denied.load(Ordering::Relaxed)
    }

    pub fn summary(&self) -> String {
        if self.low_latency() {
            self.config_summary.clone()
        } else {
            format!("{} (std)", self.config_summary)
        }
    }

    /// Open the capture stream preferring mono 48 kHz (FastCapture path on Android AAudio)
    /// and return its paired lock-free consumer.
    pub fn start(
        device_id: Option<&str>,
        on_error: AudioErrorCallback,
    ) -> Result<(Self, HeapCons<f32>), String> {
        let device = find_input_device(device_id)?;
        let dev_name = device_name(&device);
        let supported = device
            .default_input_config()
            .map_err(|e| format!("default input config failed: {e}"))?;
        let default_format = supported.sample_format();
        let base_cfg = supported.config();

        // Android AAudio selects the FastCapture low-latency path most reliably with
        // mono 48 kHz and BufferSize::Default (lets AAudio pick exact hardware burst size).
        // Desktop attempts Fixed(240) first for tight capture cadence.
        let mut candidates: Vec<(StreamConfig, SampleFormat)> = Vec::new();
        if cfg!(target_os = "android") {
            let mono_48k = StreamConfig {
                channels: 1,
                sample_rate: SAMPLE_RATE_HZ,
                buffer_size: BufferSize::Default,
            };
            candidates.push((mono_48k, SampleFormat::F32));
            candidates.push((mono_48k, SampleFormat::I16));
            candidates.push((
                StreamConfig {
                    channels: base_cfg.channels,
                    sample_rate: base_cfg.sample_rate,
                    buffer_size: BufferSize::Default,
                },
                default_format,
            ));
        } else {
            let mono_fixed = StreamConfig {
                channels: 1,
                sample_rate: SAMPLE_RATE_HZ,
                buffer_size: BufferSize::Fixed(FRAME_SAMPLES_5MS as u32),
            };
            let mono_default = StreamConfig {
                channels: 1,
                sample_rate: SAMPLE_RATE_HZ,
                buffer_size: BufferSize::Default,
            };
            candidates.push((mono_fixed, default_format));
            candidates.push((mono_default, default_format));
            candidates.push((
                StreamConfig {
                    channels: base_cfg.channels,
                    sample_rate: base_cfg.sample_rate,
                    buffer_size: BufferSize::Fixed(FRAME_SAMPLES_5MS as u32),
                },
                default_format,
            ));
            candidates.push((
                StreamConfig {
                    channels: base_cfg.channels,
                    sample_rate: base_cfg.sample_rate,
                    buffer_size: BufferSize::Default,
                },
                default_format,
            ));
        }

        let mut last_err = String::new();
        for (cfg, sample_format) in candidates {
            let rb = HeapRb::<f32>::new(INPUT_RING_SAMPLES);
            let (prod, cons) = rb.split();
            let low_latency_denied = Arc::new(AtomicBool::new(false));
            let denied_flag = Arc::clone(&low_latency_denied);
            let err_cb = Arc::clone(&on_error);
            let err_fn = move |err: cpal::Error| match err.kind() {
                ErrorKind::Xrun => {}
                ErrorKind::RealtimeDenied => {
                    denied_flag.store(true, Ordering::Relaxed);
                }
                _ => {
                    err_cb(format!("Microphone stream error: {err}"));
                }
            };

            let built = match sample_format {
                SampleFormat::F32 => build_f32_input(&device, cfg, prod, err_fn),
                SampleFormat::I16 => build_i16_input(&device, cfg, prod, err_fn),
                other => {
                    last_err = format!("unsupported input sample format: {other:?}");
                    continue;
                }
            };

            match built {
                Ok(stream) => {
                    stream
                        .play()
                        .map_err(|e| format!("input stream play failed: {e}"))?;
                    let fmt_str = match sample_format {
                        SampleFormat::F32 => "f32",
                        SampleFormat::I16 => "i16",
                        _ => "pcm",
                    };
                    let ch_str = if cfg.channels == 1 { "mono" } else { "stereo" };
                    let period = stream
                        .buffer_size()
                        .map(|f| format!("{f}f"))
                        .unwrap_or_else(|_| "auto".to_string());
                    let mode_tag = if low_latency_denied.load(Ordering::Relaxed) {
                        "std"
                    } else {
                        "LL"
                    };
                    let config_summary = format!(
                        "{} Hz {} {} {} [{}]",
                        cfg.sample_rate, ch_str, fmt_str, period, mode_tag
                    );
                    return Ok((
                        Self {
                            _stream: stream,
                            device_name: dev_name,
                            sample_rate_hz: cfg.sample_rate,
                            channels: cfg.channels,
                            low_latency_denied,
                            config_summary,
                        },
                        cons,
                    ));
                }
                Err(e) => {
                    last_err = e;
                }
            }
        }

        Err(last_err)
    }
}

fn build_f32_input<E>(
    device: &Device,
    cfg: StreamConfig,
    mut producer: HeapProd<f32>,
    err_fn: E,
) -> Result<Stream, String>
where
    E: FnMut(cpal::Error) + Send + 'static,
{
    let channels = cfg.channels as usize;
    let device_rate = cfg.sample_rate;
    let ratio = (device_rate.max(1) as f64) / (SAMPLE_RATE_HZ as f64);
    let mut accum = 0.0f64;

    device
        .build_input_stream(
            cfg,
            move |data: &[f32], _| {
                for frame in data.chunks(channels) {
                    let mono = if channels == 1 {
                        frame[0]
                    } else {
                        frame.iter().copied().sum::<f32>() / (channels.max(1) as f32)
                    };
                    if device_rate == SAMPLE_RATE_HZ {
                        let _ = producer.try_push(mono);
                    } else {
                        accum += 1.0;
                        while accum >= ratio {
                            let _ = producer.try_push(mono);
                            accum -= ratio;
                        }
                    }
                }
            },
            err_fn,
            None,
        )
        .map_err(|e| format!("failed to build f32 input stream: {e}"))
}

fn build_i16_input<E>(
    device: &Device,
    cfg: StreamConfig,
    mut producer: HeapProd<f32>,
    err_fn: E,
) -> Result<Stream, String>
where
    E: FnMut(cpal::Error) + Send + 'static,
{
    let channels = cfg.channels as usize;
    let device_rate = cfg.sample_rate;
    let ratio = (device_rate.max(1) as f64) / (SAMPLE_RATE_HZ as f64);
    let mut accum = 0.0f64;

    device
        .build_input_stream(
            cfg,
            move |data: &[i16], _| {
                for frame in data.chunks(channels) {
                    let mono = if channels == 1 {
                        (frame[0] as f32) / (i16::MAX as f32)
                    } else {
                        let sum: f32 = frame
                            .iter()
                            .map(|&s| (s as f32) / (i16::MAX as f32))
                            .sum();
                        sum / (channels.max(1) as f32)
                    };
                    if device_rate == SAMPLE_RATE_HZ {
                        let _ = producer.try_push(mono);
                    } else {
                        accum += 1.0;
                        while accum >= ratio {
                            let _ = producer.try_push(mono);
                            accum -= ratio;
                        }
                    }
                }
            },
            err_fn,
            None,
        )
        .map_err(|e| format!("failed to build i16 input stream: {e}"))
}
