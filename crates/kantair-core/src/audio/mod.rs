//! Audio stream configuration and device descriptor types.

use serde::{Deserialize, Serialize};

/// Standard Kantair internal sample rate (matches Android AAudio & Windows WASAPI defaults).
pub const SAMPLE_RATE_HZ: u32 = 48_000;
/// 5 ms mono frame at 48 kHz (240 samples = 480 bytes of PCM16).
pub const FRAME_SAMPLES_5MS: usize = 240;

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
}
