//! Cross-platform audio stream configuration, device enumeration, and lock-free `cpal` I/O.

use std::sync::Arc;

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{BufferSize, Device, SampleFormat, Stream, StreamConfig};
use ringbuf::traits::{Consumer, Producer};
use ringbuf::{HeapCons, HeapProd};
use serde::{Deserialize, Serialize};

/// Callback invoked when the underlying OS audio stream encounters a runtime error
/// (device unplugged, WASAPI invalidated, AAudio disconnected, etc.).
pub type AudioErrorCallback = Arc<dyn Fn(String) + Send + Sync>;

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

/// Enumerate active system audio output endpoints (Windows WASAPI / Android Oboe / macOS CoreAudio).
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

/// Active low-latency output stream pulling mono 48 kHz `f32` samples from a lock-free ring buffer.
pub struct AudioOutputStream {
    _stream: Stream,
    pub device_name: String,
    pub sample_rate_hz: u32,
    pub channels: u16,
}

impl AudioOutputStream {
    pub fn start(
        device_id: Option<&str>,
        consumer: HeapCons<f32>,
        on_error: AudioErrorCallback,
    ) -> Result<Self, String> {
        let device = find_output_device(device_id)?;
        let dev_name = device_name(&device);
        let supported = device
            .default_output_config()
            .map_err(|e| format!("default output config failed: {e}"))?;
        let sample_format = supported.sample_format();
        let base_cfg = supported.config();
        let channels = base_cfg.channels as usize;
        let device_rate = base_cfg.sample_rate;

        let preferred_cfg = StreamConfig {
            channels: base_cfg.channels,
            sample_rate: device_rate,
            buffer_size: BufferSize::Fixed(FRAME_SAMPLES_5MS as u32),
        };
        let fallback_cfg = StreamConfig {
            channels: base_cfg.channels,
            sample_rate: device_rate,
            buffer_size: BufferSize::Default,
        };

        let err_cb = Arc::clone(&on_error);
        let err_fn = move |err: cpal::Error| {
            err_cb(format!("Audio output error: {err}"));
        };

        let stream = match sample_format {
            SampleFormat::F32 => {
                return build_f32_output(
                    &device,
                    dev_name,
                    device_rate,
                    base_cfg.channels,
                    preferred_cfg,
                    fallback_cfg,
                    consumer,
                    on_error,
                );
            }
            SampleFormat::I16 => {
                build_i16_output(&device, fallback_cfg, channels, device_rate, consumer, err_fn)?
            }
            other => {
                return Err(format!("unsupported output sample format: {other:?}"));
            }
        };

        stream.play().map_err(|e| format!("output stream play failed: {e}"))?;
        Ok(Self {
            _stream: stream,
            device_name: dev_name,
            sample_rate_hz: device_rate,
            channels: base_cfg.channels,
        })
    }
}

fn build_f32_output(
    device: &Device,
    dev_name: String,
    device_rate: u32,
    channels_u16: u16,
    preferred_cfg: StreamConfig,
    fallback_cfg: StreamConfig,
    mut consumer: HeapCons<f32>,
    on_error: AudioErrorCallback,
) -> Result<AudioOutputStream, String> {
    let channels = channels_u16 as usize;
    let ratio = (SAMPLE_RATE_HZ as f64) / (device_rate.max(1) as f64);

    let try_build = |cfg: StreamConfig, mut cons: HeapCons<f32>| {
        let mut frac = 0.0f64;
        let mut cur = 0.0f32;
        let mut next = 0.0f32;
        let err_cb = Arc::clone(&on_error);
        device.build_output_stream(
            cfg,
            move |data: &mut [f32], _| {
                for frame in data.chunks_mut(channels) {
                    let sample = if device_rate == SAMPLE_RATE_HZ {
                        cons.try_pop().unwrap_or(0.0)
                    } else {
                        while frac >= 1.0 {
                            cur = next;
                            next = cons.try_pop().unwrap_or(0.0);
                            frac -= 1.0;
                        }
                        let out = cur + (next - cur) * (frac as f32);
                        frac += ratio;
                        out
                    };
                    for ch in frame {
                        *ch = sample;
                    }
                }
            },
            move |err| {
                err_cb(format!("Audio output error: {err}"));
            },
            None,
        )
    };

    // Only keep one consumer instance: prefer default if fixed buffer fails via fallback rebuild.
    let stream = match device.supported_output_configs() {
        Ok(mut configs) => {
            let supports_fixed = configs.any(|c| {
                c.sample_format() == SampleFormat::F32
                    && c.min_sample_rate() <= device_rate
                    && c.max_sample_rate() >= device_rate
                    && matches!(c.buffer_size(), cpal::SupportedBufferSize::Range { min, max } if *min <= FRAME_SAMPLES_5MS as u32 && *max >= FRAME_SAMPLES_5MS as u32)
            });
            let cfg = if supports_fixed {
                preferred_cfg
            } else {
                fallback_cfg
            };
            try_build(cfg, consumer)
        }
        Err(_) => {
            let _ = &mut consumer;
            try_build(fallback_cfg, consumer)
        }
    }
    .map_err(|e| format!("failed to build output stream: {e}"))?;

    stream
        .play()
        .map_err(|e| format!("output stream play failed: {e}"))?;
    Ok(AudioOutputStream {
        _stream: stream,
        device_name: dev_name,
        sample_rate_hz: device_rate,
        channels: channels_u16,
    })
}

fn build_i16_output<E>(
    device: &Device,
    cfg: StreamConfig,
    channels: usize,
    device_rate: u32,
    mut consumer: HeapCons<f32>,
    err_fn: E,
) -> Result<Stream, String>
where
    E: FnMut(cpal::Error) + Send + 'static,
{
    let ratio = (SAMPLE_RATE_HZ as f64) / (device_rate.max(1) as f64);
    let mut frac = 0.0f64;
    let mut cur = 0.0f32;
    let mut next = 0.0f32;
    device
        .build_output_stream(
            cfg,
            move |data: &mut [i16], _| {
                for frame in data.chunks_mut(channels) {
                    let sample = if device_rate == SAMPLE_RATE_HZ {
                        consumer.try_pop().unwrap_or(0.0)
                    } else {
                        while frac >= 1.0 {
                            cur = next;
                            next = consumer.try_pop().unwrap_or(0.0);
                            frac -= 1.0;
                        }
                        let out = cur + (next - cur) * (frac as f32);
                        frac += ratio;
                        out
                    };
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

/// Active low-latency input stream pushing mono 48 kHz `f32` samples into a lock-free ring buffer.
pub struct AudioInputStream {
    _stream: Stream,
    pub device_name: String,
    pub sample_rate_hz: u32,
}

impl AudioInputStream {
    pub fn start(
        device_id: Option<&str>,
        mut producer: HeapProd<f32>,
        on_error: AudioErrorCallback,
    ) -> Result<Self, String> {
        let device = find_input_device(device_id)?;
        let dev_name = device_name(&device);
        let supported = device
            .default_input_config()
            .map_err(|e| format!("default input config failed: {e}"))?;
        let sample_format = supported.sample_format();
        let base_cfg = supported.config();
        let channels = base_cfg.channels as usize;
        let device_rate = base_cfg.sample_rate;
        let cfg = StreamConfig {
            channels: base_cfg.channels,
            sample_rate: device_rate,
            buffer_size: BufferSize::Default,
        };
        let ratio = (device_rate.max(1) as f64) / (SAMPLE_RATE_HZ as f64);

        let stream = match sample_format {
            SampleFormat::F32 => {
                let mut accum = 0.0f64;
                let err_cb = Arc::clone(&on_error);
                device
                    .build_input_stream(
                        cfg,
                        move |data: &[f32], _| {
                            for frame in data.chunks(channels) {
                                let sum: f32 = frame.iter().copied().sum();
                                let mono = sum / (channels.max(1) as f32);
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
                        move |err| {
                            err_cb(format!("Microphone stream error: {err}"));
                        },
                        None,
                    )
                    .map_err(|e| format!("failed to build f32 input stream: {e}"))?
            }
            SampleFormat::I16 => {
                let mut accum = 0.0f64;
                let err_cb = Arc::clone(&on_error);
                device
                    .build_input_stream(
                        cfg,
                        move |data: &[i16], _| {
                            for frame in data.chunks(channels) {
                                let sum: f32 = frame
                                    .iter()
                                    .map(|&s| (s as f32) / (i16::MAX as f32))
                                    .sum();
                                let mono = sum / (channels.max(1) as f32);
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
                        move |err| {
                            err_cb(format!("Microphone stream error: {err}"));
                        },
                        None,
                    )
                    .map_err(|e| format!("failed to build i16 input stream: {e}"))?
            }
            other => return Err(format!("unsupported input sample format: {other:?}")),
        };

        stream
            .play()
            .map_err(|e| format!("input stream play failed: {e}"))?;
        Ok(Self {
            _stream: stream,
            device_name: dev_name,
            sample_rate_hz: device_rate,
        })
    }
}
