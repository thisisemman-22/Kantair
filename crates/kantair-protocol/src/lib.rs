//! Binary UDP wire protocol and pairing URI helpers for Kantair.
//!
//! Audio packet layout (12-byte big-endian header + payload <= 1188 B):
//! ```text
//!  0                   1                   2                   3
//!  0 1 2 3 4 5 6 7 8 9 0 1 2 3 4 5 6 7 8 9 0 1 2 3 4 5 6 7 8 9 0 1
//! +-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+
//! |         Magic ("KT")          |   Version (1) |  Codec/Flags  |
//! +-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+
//! |   client_id   |           seq_num (24-bit)                    |
//! +-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+
//! |                         timestamp_us                          |
//! +-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+
//! ```

use core::fmt;
use serde::{Deserialize, Serialize};
use std::net::IpAddr;

/// Two-byte protocol magic ("KT").
pub const MAGIC: [u8; 2] = *b"KT";
/// Current wire protocol version.
pub const PROTOCOL_VERSION: u8 = 1;
/// Fixed header length in bytes.
pub const HEADER_LEN: usize = 12;
/// Maximum UDP packet size (kept below typical Ethernet/Wi-Fi MTU).
pub const MAX_PACKET_LEN: usize = 1200;
/// Maximum audio payload size per UDP packet.
pub const MAX_PAYLOAD_LEN: usize = MAX_PACKET_LEN - HEADER_LEN;
/// Maximum 24-bit sequence number.
pub const MAX_SEQ_NUM: u32 = 0x00FF_FFFF;

/// mDNS service type advertised by Kantair Host.
pub const MDNS_SERVICE_TYPE: &str = "_kantair._udp.local.";
/// Default control handshake port (pairing, heartbeats, RTT).
pub const DEFAULT_CONTROL_PORT: u16 = 47810;
/// Default UDP audio streaming port.
pub const DEFAULT_AUDIO_PORT: u16 = 47811;
/// Custom URI scheme encoded into Host QR codes.
pub const PAIRING_URI_SCHEME: &str = "kantair://join";

/// Audio codec discriminator stored in bits 0..=1 of the Codec/Flags byte.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
#[repr(u8)]
pub enum CodecKind {
    /// 48 kHz mono signed 16-bit little-endian PCM (default).
    Pcm16 = 0x00,
    /// 48 kHz mono Opus (5–10 ms frames with PLC).
    Opus = 0x01,
}

impl CodecKind {
    fn from_flags(flags: u8) -> Result<Self, ProtocolError> {
        match flags & 0b0000_0011 {
            0x00 => Ok(Self::Pcm16),
            0x01 => Ok(Self::Opus),
            other => Err(ProtocolError::UnsupportedCodec(other)),
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Pcm16 => "pcm",
            Self::Opus => "opus",
        }
    }
}

/// Bit flags stored in bits 2..=7 of the Codec/Flags byte.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct PacketFlags {
    /// Sender is muted or Push-to-Talk is released.
    pub muted: bool,
    /// Packet carries comfort-silence / DTX marker.
    pub silence: bool,
}

impl PacketFlags {
    const MUTED_BIT: u8 = 1 << 2;
    const SILENCE_BIT: u8 = 1 << 3;

    pub const fn encode(self, codec: CodecKind) -> u8 {
        let mut byte = codec as u8;
        if self.muted {
            byte |= Self::MUTED_BIT;
        }
        if self.silence {
            byte |= Self::SILENCE_BIT;
        }
        byte
    }

    pub const fn from_byte(byte: u8) -> Self {
        Self {
            muted: (byte & Self::MUTED_BIT) != 0,
            silence: (byte & Self::SILENCE_BIT) != 0,
        }
    }
}

/// Parsed 12-byte Kantair UDP audio header.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AudioPacketHeader {
    pub codec: CodecKind,
    pub flags: PacketFlags,
    pub client_id: u8,
    /// 24-bit wrapping frame sequence counter.
    pub seq_num: u32,
    /// Sender monotonic capture timestamp in microseconds (wrapping u32).
    pub timestamp_us: u32,
}

/// Errors produced when encoding/decoding wire packets or pairing URIs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProtocolError {
    PacketTooShort(usize),
    BufferTooSmall { needed: usize, available: usize },
    PayloadTooLarge(usize),
    InvalidMagic([u8; 2]),
    UnsupportedVersion(u8),
    UnsupportedCodec(u8),
    InvalidPairingUri(&'static str),
}

impl fmt::Display for ProtocolError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::PacketTooShort(len) => write!(f, "packet too short: {len} bytes (need >= {HEADER_LEN})"),
            Self::BufferTooSmall { needed, available } => {
                write!(f, "output buffer too small: need {needed} bytes, got {available}")
            }
            Self::PayloadTooLarge(len) => {
                write!(f, "payload too large: {len} bytes (max {MAX_PAYLOAD_LEN})")
            }
            Self::InvalidMagic(m) => write!(f, "invalid packet magic: {:02X?}", m),
            Self::UnsupportedVersion(v) => write!(f, "unsupported protocol version: {v}"),
            Self::UnsupportedCodec(c) => write!(f, "unsupported codec id: {c}"),
            Self::InvalidPairingUri(reason) => write!(f, "invalid pairing URI: {reason}"),
        }
    }
}

impl std::error::Error for ProtocolError {}

/// Encode a Kantair UDP audio packet into `out` with zero heap allocations.
///
/// The upper 8 bits of `header.seq_num` are masked off to fit the 24-bit wire field.
pub fn encode_packet(
    header: &AudioPacketHeader,
    payload: &[u8],
    out: &mut [u8],
) -> Result<usize, ProtocolError> {
    if payload.len() > MAX_PAYLOAD_LEN {
        return Err(ProtocolError::PayloadTooLarge(payload.len()));
    }
    let total_len = HEADER_LEN + payload.len();
    if out.len() < total_len {
        return Err(ProtocolError::BufferTooSmall {
            needed: total_len,
            available: out.len(),
        });
    }

    let seq = header.seq_num & MAX_SEQ_NUM;
    out[0] = MAGIC[0];
    out[1] = MAGIC[1];
    out[2] = PROTOCOL_VERSION;
    out[3] = header.flags.encode(header.codec);
    out[4] = header.client_id;
    out[5] = ((seq >> 16) & 0xFF) as u8;
    out[6] = ((seq >> 8) & 0xFF) as u8;
    out[7] = (seq & 0xFF) as u8;
    out[8..12].copy_from_slice(&header.timestamp_us.to_be_bytes());
    out[HEADER_LEN..total_len].copy_from_slice(payload);

    Ok(total_len)
}

/// Decode a Kantair UDP audio packet without allocating, returning the header and payload slice.
pub fn decode_packet(buf: &[u8]) -> Result<(AudioPacketHeader, &[u8]), ProtocolError> {
    if buf.len() < HEADER_LEN {
        return Err(ProtocolError::PacketTooShort(buf.len()));
    }
    if buf.len() > MAX_PACKET_LEN {
        return Err(ProtocolError::PayloadTooLarge(buf.len() - HEADER_LEN));
    }

    let magic = [buf[0], buf[1]];
    if magic != MAGIC {
        return Err(ProtocolError::InvalidMagic(magic));
    }

    let version = buf[2];
    if version != PROTOCOL_VERSION {
        return Err(ProtocolError::UnsupportedVersion(version));
    }

    let codec_flags = buf[3];
    let codec = CodecKind::from_flags(codec_flags)?;
    let flags = PacketFlags::from_byte(codec_flags);
    let client_id = buf[4];
    let seq_num = ((buf[5] as u32) << 16) | ((buf[6] as u32) << 8) | (buf[7] as u32);
    let timestamp_us = u32::from_be_bytes([buf[8], buf[9], buf[10], buf[11]]);

    Ok((
        AudioPacketHeader {
            codec,
            flags,
            client_id,
            seq_num,
            timestamp_us,
        },
        &buf[HEADER_LEN..],
    ))
}

/// QR code / deep-link pairing URI payload.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PairingUri {
    pub host_ip: IpAddr,
    pub port: u16,
    pub pin: Option<String>,
}

impl PairingUri {
    pub fn new(host_ip: IpAddr, port: u16, pin: Option<String>) -> Self {
        let pin = pin.filter(|p| !p.trim().is_empty());
        Self { host_ip, port, pin }
    }

    /// Format as `kantair://join?ip=<ip>&port=<port>[&pin=<pin>]`.
    pub fn to_uri(&self) -> String {
        match &self.pin {
            Some(pin) => format!(
                "{PAIRING_URI_SCHEME}?ip={}&port={}&pin={pin}",
                self.host_ip, self.port
            ),
            None => format!("{PAIRING_URI_SCHEME}?ip={}&port={}", self.host_ip, self.port),
        }
    }

    /// Parse a `kantair://join?...` URI produced by a Kantair Host QR code.
    pub fn parse_uri(uri: &str) -> Result<Self, ProtocolError> {
        let prefix = format!("{PAIRING_URI_SCHEME}?");
        let query = uri
            .trim()
            .strip_prefix(&prefix)
            .ok_or(ProtocolError::InvalidPairingUri("missing kantair://join? prefix"))?;

        let mut host_ip: Option<IpAddr> = None;
        let mut port: Option<u16> = None;
        let mut pin: Option<String> = None;

        for pair in query.split('&') {
            if pair.is_empty() {
                continue;
            }
            let (key, value) = pair
                .split_once('=')
                .ok_or(ProtocolError::InvalidPairingUri("malformed query parameter"))?;
            match key {
                "ip" => {
                    let parsed = value
                        .parse::<IpAddr>()
                        .map_err(|_| ProtocolError::InvalidPairingUri("invalid IP address"))?;
                    host_ip = Some(parsed);
                }
                "port" => {
                    let parsed = value
                        .parse::<u16>()
                        .map_err(|_| ProtocolError::InvalidPairingUri("invalid port"))?;
                    if parsed == 0 {
                        return Err(ProtocolError::InvalidPairingUri("port must be non-zero"));
                    }
                    port = Some(parsed);
                }
                "pin" => {
                    if !value.is_empty() {
                        if value.len() != 4 || !value.bytes().all(|b| b.is_ascii_digit()) {
                            return Err(ProtocolError::InvalidPairingUri(
                                "PIN must be exactly 4 digits",
                            ));
                        }
                        pin = Some(value.to_string());
                    }
                }
                _ => {}
            }
        }

        let host_ip = host_ip.ok_or(ProtocolError::InvalidPairingUri("missing ip parameter"))?;
        let port = port.unwrap_or(DEFAULT_CONTROL_PORT);
        Ok(Self { host_ip, port, pin })
    }
}

/// Jitter buffer target preset balancing latency against Wi-Fi packet jitter resilience.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum JitterPreset {
    /// 1 frame (5 ms) — clean 5 GHz Wi-Fi, minimum possible delay.
    UltraLow,
    /// 2 frames (10 ms) — recommended default for home Wi-Fi.
    #[default]
    Balanced,
    /// 4 frames (20 ms) — resilient for crowded 2.4 GHz or multi-mic party Wi-Fi.
    PartyWifi,
}

impl JitterPreset {
    pub const fn target_frames(self) -> usize {
        match self {
            Self::UltraLow => 1,
            Self::Balanced => 2,
            Self::PartyWifi => 4,
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::UltraLow => "Ultra-Low (5 ms)",
            Self::Balanced => "Balanced (10 ms)",
            Self::PartyWifi => "Party Wi-Fi (20 ms)",
        }
    }
}

/// Newline-delimited JSON control messages exchanged over the TCP control port.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum ControlMessage {
    Hello {
        client_name: String,
        pin: Option<String>,
        preferred_codec: CodecKind,
    },
    Welcome {
        client_id: u8,
        audio_port: u16,
        active_codec: CodecKind,
        sample_rate_hz: u32,
        frame_samples: usize,
    },
    Rejected {
        reason: String,
    },
    Kicked {
        reason: String,
    },
    SetCodec {
        codec: CodecKind,
    },
    Ping {
        client_id: u8,
        sent_us: u64,
    },
    Pong {
        client_id: u8,
        sent_us: u64,
        host_us: u64,
    },
    ClientUpdate {
        client_id: u8,
        input_gain_db: f32,
        muted: bool,
        ptt_mode: bool,
        #[serde(default)]
        rtt_ms: Option<f32>,
    },
    Goodbye {
        client_id: u8,
    },
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::Ipv4Addr;

    #[test]
    fn roundtrip_pcm_packet() {
        let header = AudioPacketHeader {
            codec: CodecKind::Pcm16,
            flags: PacketFlags {
                muted: false,
                silence: false,
            },
            client_id: 3,
            seq_num: 42_199,
            timestamp_us: 1_234_567,
        };
        let payload = vec![0xABu8; 480];
        let mut buf = [0u8; MAX_PACKET_LEN];

        let written = encode_packet(&header, &payload, &mut buf).unwrap();
        assert_eq!(written, HEADER_LEN + 480);

        let (decoded, decoded_payload) = decode_packet(&buf[..written]).unwrap();
        assert_eq!(decoded, header);
        assert_eq!(decoded_payload, payload.as_slice());
    }

    #[test]
    fn masks_24bit_seq_and_preserves_flags() {
        let header = AudioPacketHeader {
            codec: CodecKind::Opus,
            flags: PacketFlags {
                muted: true,
                silence: true,
            },
            client_id: 1,
            seq_num: 0x05_AB_CD_EF,
            timestamp_us: 99,
        };
        let mut buf = [0u8; 64];
        let written = encode_packet(&header, &[1, 2, 3, 4], &mut buf).unwrap();
        let (decoded, payload) = decode_packet(&buf[..written]).unwrap();

        assert_eq!(decoded.codec, CodecKind::Opus);
        assert!(decoded.flags.muted);
        assert!(decoded.flags.silence);
        assert_eq!(decoded.seq_num, 0x00_AB_CD_EF);
        assert_eq!(payload, &[1, 2, 3, 4]);
    }

    #[test]
    fn rejects_invalid_magic_version_and_oversized_payload() {
        let mut buf = [0u8; MAX_PACKET_LEN];
        let header = AudioPacketHeader {
            codec: CodecKind::Pcm16,
            flags: PacketFlags::default(),
            client_id: 0,
            seq_num: 0,
            timestamp_us: 0,
        };
        let n = encode_packet(&header, &[0u8; 8], &mut buf).unwrap();

        buf[0] = b'X';
        assert_eq!(decode_packet(&buf[..n]), Err(ProtocolError::InvalidMagic([b'X', b'T'])));

        buf[0] = b'K';
        buf[2] = 9;
        assert_eq!(decode_packet(&buf[..n]), Err(ProtocolError::UnsupportedVersion(9)));

        assert_eq!(
            decode_packet(&buf[..4]),
            Err(ProtocolError::PacketTooShort(4))
        );

        let oversized = vec![0u8; MAX_PAYLOAD_LEN + 1];
        assert_eq!(
            encode_packet(&header, &oversized, &mut buf),
            Err(ProtocolError::PayloadTooLarge(MAX_PAYLOAD_LEN + 1))
        );
    }

    #[test]
    fn pairing_uri_roundtrip_with_and_without_pin() {
        let ip = IpAddr::V4(Ipv4Addr::new(192, 168, 1, 42));
        let open = PairingUri::new(ip, DEFAULT_CONTROL_PORT, None);
        let uri_open = open.to_uri();
        assert_eq!(uri_open, "kantair://join?ip=192.168.1.42&port=47810");
        assert_eq!(PairingUri::parse_uri(&uri_open).unwrap(), open);

        let locked = PairingUri::new(ip, 48000, Some("4829".to_string()));
        let uri_locked = locked.to_uri();
        assert_eq!(uri_locked, "kantair://join?ip=192.168.1.42&port=48000&pin=4829");
        assert_eq!(PairingUri::parse_uri(&uri_locked).unwrap(), locked);

        assert!(PairingUri::parse_uri("kantair://join?ip=192.168.1.42&pin=12").is_err());
        assert!(PairingUri::parse_uri("https://example.com").is_err());
    }

    #[test]
    fn control_message_json_roundtrip() {
        let messages = vec![
            ControlMessage::Hello {
                client_name: "Emman Pixel".to_string(),
                pin: Some("1234".to_string()),
                preferred_codec: CodecKind::Opus,
            },
            ControlMessage::Welcome {
                client_id: 2,
                audio_port: DEFAULT_AUDIO_PORT,
                active_codec: CodecKind::Pcm16,
                sample_rate_hz: 48_000,
                frame_samples: 240,
            },
            ControlMessage::Rejected {
                reason: "Invalid PIN".to_string(),
            },
            ControlMessage::Kicked {
                reason: "Removed by Host".to_string(),
            },
            ControlMessage::SetCodec {
                codec: CodecKind::Opus,
            },
            ControlMessage::Ping {
                client_id: 2,
                sent_us: 100_500,
            },
            ControlMessage::Pong {
                client_id: 2,
                sent_us: 100_500,
                host_us: 200_900,
            },
            ControlMessage::ClientUpdate {
                client_id: 2,
                input_gain_db: 3.5,
                muted: false,
                ptt_mode: true,
                rtt_ms: Some(12.4),
            },
            ControlMessage::Goodbye { client_id: 2 },
        ];

        for msg in messages {
            let json = serde_json::to_string(&msg).expect("serialize ControlMessage");
            let decoded: ControlMessage =
                serde_json::from_str(&json).expect("deserialize ControlMessage");
            assert_eq!(decoded, msg);
        }

        // Verify backwards compatibility when rtt_ms is omitted.
        let legacy = r#"{"type":"clientUpdate","client_id":2,"input_gain_db":0.0,"muted":false,"ptt_mode":false}"#;
        let parsed: ControlMessage = serde_json::from_str(legacy).expect("legacy clientUpdate");
        assert!(matches!(parsed, ControlMessage::ClientUpdate { rtt_ms: None, .. }));

        assert_eq!(JitterPreset::UltraLow.target_frames(), 1);
        assert_eq!(JitterPreset::Balanced.target_frames(), 2);
        assert_eq!(JitterPreset::PartyWifi.target_frames(), 4);
    }
}
