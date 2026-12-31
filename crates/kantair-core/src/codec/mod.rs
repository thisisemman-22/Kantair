//! Pluggable audio codec trait with zero-latency PCM16 and pure-Rust Opus implementations.

use kantair_protocol::CodecKind;
use opus_pure::{Application, OpusDecoder, OpusEncoder};

/// Trait implemented by Kantair wire codecs (PCM16 default; switchable Opus).
pub trait AudioCodec {
    fn kind(&self) -> CodecKind;
    /// Encode normalized `f32` samples (`[-1.0, 1.0]`) into `out`, returning bytes written.
    fn encode(&mut self, samples: &[f32], out: &mut [u8]) -> Result<usize, CodecError>;
    /// Decode wire bytes into normalized `f32` samples, returning samples written.
    fn decode(&mut self, payload: &[u8], out: &mut [f32]) -> Result<usize, CodecError>;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CodecError {
    BufferTooSmall { needed: usize, available: usize },
    InvalidPayloadLength(usize),
    Backend(String),
}

impl std::fmt::Display for CodecError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::BufferTooSmall { needed, available } => {
                write!(f, "codec buffer too small: need {needed}, got {available}")
            }
            Self::InvalidPayloadLength(len) => write!(f, "invalid codec payload length: {len}"),
            Self::Backend(msg) => write!(f, "codec error: {msg}"),
        }
    }
}

impl std::error::Error for CodecError {}

/// Uncompressed 48 kHz mono 16-bit little-endian PCM codec (zero codec lookahead).
#[derive(Debug, Default)]
pub struct Pcm16Codec;

impl Pcm16Codec {
    pub const fn new() -> Self {
        Self
    }
}

impl AudioCodec for Pcm16Codec {
    fn kind(&self) -> CodecKind {
        CodecKind::Pcm16
    }

    fn encode(&mut self, samples: &[f32], out: &mut [u8]) -> Result<usize, CodecError> {
        let needed = samples.len() * 2;
        if out.len() < needed {
            return Err(CodecError::BufferTooSmall {
                needed,
                available: out.len(),
            });
        }

        for (i, &sample) in samples.iter().enumerate() {
            let clamped = sample.clamp(-1.0, 1.0);
            let s16 = (clamped * i16::MAX as f32).round() as i16;
            let bytes = s16.to_le_bytes();
            out[i * 2] = bytes[0];
            out[i * 2 + 1] = bytes[1];
        }

        Ok(needed)
    }

    fn decode(&mut self, payload: &[u8], out: &mut [f32]) -> Result<usize, CodecError> {
        if payload.len() % 2 != 0 {
            return Err(CodecError::InvalidPayloadLength(payload.len()));
        }
        let sample_count = payload.len() / 2;
        if out.len() < sample_count {
            return Err(CodecError::BufferTooSmall {
                needed: sample_count,
                available: out.len(),
            });
        }

        for i in 0..sample_count {
            let s16 = i16::from_le_bytes([payload[i * 2], payload[i * 2 + 1]]);
            out[i] = (s16 as f32) / (i16::MAX as f32);
        }

        Ok(sample_count)
    }
}

/// Pure-Rust Opus codec (48 kHz mono, `RestrictedLowDelay`, 5 ms / 240-sample frames + PLC).
pub struct OpusCodec {
    encoder: OpusEncoder,
    decoder: OpusDecoder,
    frame_samples: usize,
}

impl OpusCodec {
    pub fn new(sample_rate_hz: u32, frame_samples: usize) -> Result<Self, CodecError> {
        let sr = sample_rate_hz as i32;
        let mut encoder = OpusEncoder::new(sr, 1, Application::RestrictedLowDelay)
            .map_err(|e| CodecError::Backend(format!("opus encoder init: {e}")))?;
        encoder.bitrate_bps = 96_000;
        encoder.complexity = 5;

        let decoder = OpusDecoder::new(sr, 1)
            .map_err(|e| CodecError::Backend(format!("opus decoder init: {e}")))?;

        Ok(Self {
            encoder,
            decoder,
            frame_samples,
        })
    }

    /// Generate Packet Loss Concealment (PLC) samples for one dropped frame.
    pub fn decode_plc(&mut self, out: &mut [f32]) -> Result<usize, CodecError> {
        let frame_size = self.frame_samples.min(out.len());
        self.decoder
            .decode(&[], frame_size, &mut out[..frame_size])
            .map_err(|e| CodecError::Backend(format!("opus plc: {e}")))
    }
}

impl AudioCodec for OpusCodec {
    fn kind(&self) -> CodecKind {
        CodecKind::Opus
    }

    fn encode(&mut self, samples: &[f32], out: &mut [u8]) -> Result<usize, CodecError> {
        let frame_size = samples.len().min(self.frame_samples);
        self.encoder
            .encode(&samples[..frame_size], frame_size, out)
            .map_err(|e| CodecError::Backend(format!("opus encode: {e}")))
    }

    fn decode(&mut self, payload: &[u8], out: &mut [f32]) -> Result<usize, CodecError> {
        let frame_size = self.frame_samples.min(out.len());
        self.decoder
            .decode(payload, frame_size, &mut out[..frame_size])
            .map_err(|e| CodecError::Backend(format!("opus decode: {e}")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::{FRAME_SAMPLES_5MS, SAMPLE_RATE_HZ};
    use std::f32::consts::PI;

    #[test]
    fn pcm16_roundtrip_and_clamping() {
        let mut codec = Pcm16Codec::new();
        let mut input = [0.0f32; FRAME_SAMPLES_5MS];
        input[0] = 0.0;
        input[1] = 0.5;
        input[2] = -0.5;
        input[3] = 1.5; // should clamp to +1.0
        input[4] = -1.5; // should clamp to -1.0

        let mut encoded = [0u8; FRAME_SAMPLES_5MS * 2];
        let written = codec.encode(&input, &mut encoded).unwrap();
        assert_eq!(written, 480);

        let mut decoded = [0.0f32; FRAME_SAMPLES_5MS];
        let count = codec.decode(&encoded[..written], &mut decoded).unwrap();
        assert_eq!(count, FRAME_SAMPLES_5MS);

        assert!(decoded[0].abs() < 1e-4);
        assert!((decoded[1] - 0.5).abs() < 1e-3);
        assert!((decoded[2] + 0.5).abs() < 1e-3);
        assert!((decoded[3] - 1.0).abs() < 1e-3);
        assert!((decoded[4] + 1.0).abs() < 1e-3);
    }

    #[test]
    fn pcm16_rejects_odd_payload_length() {
        let mut codec = Pcm16Codec::new();
        let mut out = [0.0f32; 8];
        assert_eq!(
            codec.decode(&[1, 2, 3], &mut out),
            Err(CodecError::InvalidPayloadLength(3))
        );
    }

    #[test]
    fn opus_roundtrip_and_plc_stay_finite() {
        let mut codec = OpusCodec::new(SAMPLE_RATE_HZ, FRAME_SAMPLES_5MS).unwrap();
        let mut input = [0.0f32; FRAME_SAMPLES_5MS];
        let mut packet = [0u8; 1024];
        let mut decoded = [0.0f32; FRAME_SAMPLES_5MS];
        let mut energy = 0.0f32;

        // Warm up Opus encoder/decoder over several 5 ms frames of a 440 Hz vocal tone.
        for frame_idx in 0..8 {
            for i in 0..FRAME_SAMPLES_5MS {
                let t = (frame_idx * FRAME_SAMPLES_5MS + i) as f32 / SAMPLE_RATE_HZ as f32;
                input[i] = (2.0 * PI * 440.0 * t).sin() * 0.5;
            }
            let nbytes = codec.encode(&input, &mut packet).unwrap();
            assert!(nbytes > 0 && nbytes < 400, "unexpected opus packet size: {nbytes}");
            let nsamples = codec.decode(&packet[..nbytes], &mut decoded).unwrap();
            assert_eq!(nsamples, FRAME_SAMPLES_5MS);
            assert!(decoded.iter().all(|s| s.is_finite()));
            if frame_idx >= 3 {
                energy += decoded.iter().map(|s| s * s).sum::<f32>();
            }
        }
        assert!(energy > 1.0, "decoded Opus sine wave should carry energy, got {energy}");

        let plc_samples = codec.decode_plc(&mut decoded).unwrap();
        assert_eq!(plc_samples, FRAME_SAMPLES_5MS);
        assert!(decoded.iter().all(|s| s.is_finite()));
    }
}
