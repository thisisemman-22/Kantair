use std::net::{IpAddr, Ipv4Addr};

use kantair_core::{
    dsp::{ChannelStrip, MasterBus},
    CoreInfo,
};
use kantair_protocol::{PairingUri, DEFAULT_CONTROL_PORT};
use serde::Serialize;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct HostInfo {
    version: String,
    sample_rate_hz: u32,
    frame_samples_5ms: usize,
    default_control_port: u16,
    default_audio_port: u16,
    mdns_service_type: String,
    pairing_uri: String,
    pin_enabled: bool,
}

#[tauri::command]
fn get_host_info() -> HostInfo {
    let core = CoreInfo::current();
    let pairing = PairingUri::new(
        IpAddr::V4(Ipv4Addr::LOCALHOST),
        DEFAULT_CONTROL_PORT,
        None,
    );
    HostInfo {
        version: core.version,
        sample_rate_hz: core.sample_rate_hz,
        frame_samples_5ms: core.frame_samples_5ms,
        default_control_port: core.default_control_port,
        default_audio_port: core.default_audio_port,
        mdns_service_type: core.mdns_service_type,
        pairing_uri: pairing.to_uri(),
        pin_enabled: false,
    }
}

/// Runs a lightweight silent/test pulse through the real `kantair-core` DSP chain
/// to confirm the Rust audio core is linked and live in Phase 0.
#[tauri::command]
fn preview_dsp_meter() -> f32 {
    let mut strip = ChannelStrip::new(kantair_core::audio::SAMPLE_RATE_HZ as f32);
    let mut bus = MasterBus::new(kantair_core::audio::SAMPLE_RATE_HZ as f32);
    let mut buf = [0.0f32; kantair_core::audio::FRAME_SAMPLES_5MS];
    for (i, sample) in buf.iter_mut().enumerate() {
        *sample = (i as f32 * 0.14).sin() * 0.25;
    }
    let _ = strip.process_frame(&mut buf);
    bus.process_frame(&mut buf)
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![get_host_info, preview_dsp_meter])
        .run(tauri::generate_context!())
        .expect("error while running Kantair Host");
}
