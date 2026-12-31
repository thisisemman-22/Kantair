//! Pluggable audio codec trait and zero-latency PCM16 mono implementation.

use kantair_protocol::CodecKind;

/// Trait implemented by Kantair wire codecs (PCM16 default; Opus plugged in next).
pub trait AudioCodec {
    fn kind(&self) -> CodecKind;
    /// Encode normalized `f32` samples (`[-1.0, 1.0]`) into `out`, returning bytes written.
    fn encode(&mut self, samples: &[f32], out: &mut [u8]) -> Result<usize, CodecError>;
    /// Decode wire bytes into normalized `f32` samples, returning samples written.
    fn decode(&mut self, payload: &[u8], out: &mut [f32]) -> Result<usize, CodecError>;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CodecError {
    BufferTooSmall { needed: usize, available: usize },
    InvalidPayloadLength(usize),
}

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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::FRAME_SAMPLES_5MS;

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
}
