//! Shared low-latency audio, codec, DSP, jitter buffer, networking, and engine core for Kantair.

pub mod audio;
pub mod codec;
pub mod dsp;
pub mod engine;
pub mod jitter;
pub mod net;

use kantair_protocol::{DEFAULT_AUDIO_PORT, DEFAULT_CONTROL_PORT, MDNS_SERVICE_TYPE};
use serde::{Deserialize, Serialize};

/// Snapshot of core engine configuration exposed to Tauri apps.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CoreInfo {
    pub version: String,
    pub sample_rate_hz: u32,
    pub frame_samples_5ms: usize,
    pub default_control_port: u16,
    pub default_audio_port: u16,
    pub mdns_service_type: String,
}

impl CoreInfo {
    pub fn current() -> Self {
        Self {
            version: env!("CARGO_PKG_VERSION").to_string(),
            sample_rate_hz: audio::SAMPLE_RATE_HZ,
            frame_samples_5ms: audio::FRAME_SAMPLES_5MS,
            default_control_port: DEFAULT_CONTROL_PORT,
            default_audio_port: DEFAULT_AUDIO_PORT,
            mdns_service_type: MDNS_SERVICE_TYPE.to_string(),
        }
    }
}
