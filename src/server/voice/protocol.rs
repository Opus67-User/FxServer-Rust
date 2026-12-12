use std::{io, sync::Arc};

use prost::Message;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

pub(super) const VERSION: u16 = 0;
pub(super) const AUDIO: u16 = 1;
pub(super) const AUTHENTICATE: u16 = 2;
pub(super) const PING: u16 = 3;
pub(super) const REJECT: u16 = 4;
pub(super) const SERVER_SYNC: u16 = 5;
pub(super) const CHANNEL_REMOVE: u16 = 6;
pub(super) const CHANNEL_STATE: u16 = 7;
pub(super) const USER_REMOVE: u16 = 8;
pub(super) const USER_STATE: u16 = 9;
pub(super) const CRYPT_SETUP: u16 = 15;
pub(super) const VOICE_TARGET: u16 = 19;
pub(super) const CODEC_VERSION: u16 = 21;

const HEADER_SIZE: usize = 6;
const MAX_FRAME: usize = 8192;
const MAX_AUDIO: usize = 1024;
const OPUS: u8 = 4 << 5;

pub(super) type Packet = Arc<[u8]>;

pub(super) fn encode(kind: u16, message: impl Message) -> Packet {
    frame(kind, &message.encode_to_vec())
}

pub(super) fn tunneled_audio(packet: &[u8]) -> Option<&[u8]> {
    let (header, audio) = packet.split_at_checked(HEADER_SIZE)?;
    header.starts_with(&AUDIO.to_be_bytes()).then_some(audio)
}

fn frame(kind: u16, data: &[u8]) -> Packet {
    let mut packet = Vec::with_capacity(HEADER_SIZE + data.len());
    packet.extend_from_slice(&kind.to_be_bytes());
    packet.extend_from_slice(&(data.len() as u32).to_be_bytes());
    packet.extend_from_slice(data);
    packet.into()
}

#[derive(Default)]
pub(super) struct Frames {
    buffer: Vec<u8>,
}

impl Frames {
    pub(super) async fn receive(
        &mut self,
        stream: &mut (impl AsyncRead + Unpin),
    ) -> io::Result<(u16, Vec<u8>)> {
        loop {
            if let Some((header, data)) = self.buffer.split_first_chunk::<HEADER_SIZE>() {
                let kind = u16::from_be_bytes([header[0], header[1]]);
                let size =
                    u32::from_be_bytes([header[2], header[3], header[4], header[5]]) as usize;
                if size > MAX_FRAME {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        "Mumble packet exceeds its size limit",
                    ));
                }
                if let Some(body) = data.get(..size) {
                    let body = body.to_vec();
                    self.buffer.drain(..HEADER_SIZE + size);
                    return Ok((kind, body));
                }
            }
            let mut chunk = [0; 4096];
            let count = stream.read(&mut chunk).await?;
            if count == 0 {
                return Err(io::ErrorKind::UnexpectedEof.into());
            }
            self.buffer.extend_from_slice(&chunk[..count]);
        }
    }
}

pub(super) async fn send(stream: &mut (impl AsyncWrite + Unpin), packet: &[u8]) -> io::Result<()> {
    stream.write_all(packet).await?;
    stream.flush().await
}

pub(super) struct RelayAudio {
    pub(super) target: u8,
    pub(super) full: Packet,
    pub(super) unpositioned: Packet,
}

pub(super) fn relay_audio(session: u32, data: &[u8]) -> Option<RelayAudio> {
    let (&header, payload) = data.split_first()?;
    let target = header & 0x1f;
    if header & 0xe0 != OPUS || data.len() > MAX_AUDIO {
        return None;
    }
    let (_, audio) = read_int(payload)?;
    let (length, audio) = read_int(audio)?;
    if length > 0x3fff {
        return None;
    }
    let length = (length & 0x1fff) as usize;
    let rest = audio.get(length..)?;
    if !matches!(rest.len(), 0 | 12 | 16) {
        return None;
    }
    let mut bytes = vec![if target == 31 { OPUS } else { OPUS | 3 }];
    write_int(&mut bytes, session);
    bytes.extend_from_slice(payload);
    let full = frame(AUDIO, &bytes);
    let unpositioned = if rest.is_empty() || target == 31 {
        Arc::clone(&full)
    } else {
        frame(AUDIO, &bytes[..bytes.len() - rest.len()])
    };
    Some(RelayAudio {
        target,
        full,
        unpositioned,
    })
}

fn read_int(data: &[u8]) -> Option<(u64, &[u8])> {
    let (&head, body) = data.split_first()?;
    let (prefix, length) = match head {
        0..=0x7f => return Some((u64::from(head), body)),
        0x80..=0xbf => (head & 0x3f, 1),
        0xc0..=0xdf => (head & 0x1f, 2),
        0xe0..=0xef => (head & 0x0f, 3),
        0xf0 => (0, 4),
        0xf4 => (0, 8),
        _ => return None,
    };
    let (encoded, rest) = body.split_at_checked(length)?;
    let value = encoded
        .iter()
        .fold(u64::from(prefix), |acc, &byte| (acc << 8) | u64::from(byte));
    Some((value, rest))
}

fn write_int(buffer: &mut Vec<u8>, value: u32) {
    let octets = value.to_be_bytes();
    match value {
        0..=0x7f => buffer.push(octets[3]),
        0x80..=0x3fff => buffer.extend_from_slice(&[0x80 | octets[2], octets[3]]),
        0x4000..=0x1f_ffff => buffer.extend_from_slice(&[0xc0 | octets[1], octets[2], octets[3]]),
        0x20_0000..=0xfff_ffff => {
            buffer.extend_from_slice(&[0xe0 | octets[0], octets[1], octets[2], octets[3]])
        }
        _ => {
            buffer.push(0xf0);
            buffer.extend_from_slice(&octets);
        }
    }
}

#[derive(Message)]
pub(super) struct Version {
    #[prost(uint32, tag = "1")]
    pub(super) version: u32,
    #[prost(string, tag = "2")]
    pub(super) release: String,
    #[prost(string, tag = "4")]
    pub(super) os_version: String,
}

#[derive(Message)]
pub(super) struct Authenticate {
    #[prost(string, tag = "1")]
    pub(super) username: String,
    #[prost(bool, tag = "5")]
    pub(super) opus: bool,
}

#[derive(Message)]
pub(super) struct Ping {
    #[prost(uint64, optional, tag = "1")]
    pub(super) timestamp: Option<u64>,
    #[prost(uint32, optional, tag = "2")]
    pub(super) good: Option<u32>,
}

#[derive(Message)]
pub(super) struct Reject {
    #[prost(uint32, tag = "1")]
    pub(super) kind: u32,
    #[prost(string, tag = "2")]
    pub(super) reason: String,
}

#[derive(Message)]
pub(super) struct ServerSync {
    #[prost(uint32, tag = "1")]
    pub(super) session: u32,
    #[prost(uint32, tag = "2")]
    pub(super) max_bandwidth: u32,
}

#[derive(Message)]
pub(super) struct ChannelState {
    #[prost(uint32, optional, tag = "1")]
    pub(super) channel_id: Option<u32>,
    #[prost(uint32, optional, tag = "2")]
    pub(super) parent: Option<u32>,
    #[prost(string, tag = "3")]
    pub(super) name: String,
    #[prost(bool, optional, tag = "8")]
    pub(super) temporary: Option<bool>,
}

#[derive(Message, PartialEq)]
pub(super) struct UserState {
    #[prost(uint32, optional, tag = "1")]
    pub(super) session: Option<u32>,
    #[prost(uint32, optional, tag = "2")]
    pub(super) actor: Option<u32>,
    #[prost(string, optional, tag = "3")]
    pub(super) name: Option<String>,
    #[prost(uint32, optional, tag = "5")]
    pub(super) channel_id: Option<u32>,
    #[prost(bool, optional, tag = "6")]
    pub(super) mute: Option<bool>,
    #[prost(bool, optional, tag = "9")]
    pub(super) self_mute: Option<bool>,
    #[prost(bool, optional, tag = "10")]
    pub(super) self_deaf: Option<bool>,
    #[prost(bytes, optional, tag = "12")]
    pub(super) plugin_context: Option<Vec<u8>>,
    #[prost(uint32, repeated, packed = "false", tag = "21")]
    pub(super) listening_channel_add: Vec<u32>,
    #[prost(uint32, repeated, packed = "false", tag = "22")]
    pub(super) listening_channel_remove: Vec<u32>,
}

#[derive(Message)]
pub(super) struct VoiceTarget {
    #[prost(uint32, tag = "1")]
    pub(super) id: u32,
    #[prost(message, repeated, tag = "2")]
    pub(super) targets: Vec<Target>,
}

#[derive(Clone, Message)]
pub(super) struct Target {
    #[prost(uint32, repeated, packed = "false", tag = "1")]
    pub(super) session: Vec<u32>,
    #[prost(uint32, optional, tag = "2")]
    pub(super) channel_id: Option<u32>,
    #[prost(bool, tag = "5")]
    pub(super) children: bool,
}

#[derive(Message)]
pub(super) struct UserRemove {
    #[prost(uint32, required, tag = "1")]
    pub(super) session: u32,
}

#[derive(Message)]
pub(super) struct ChannelRemove {
    #[prost(uint32, required, tag = "1")]
    pub(super) channel_id: u32,
}

#[derive(Message)]
pub(super) struct CryptSetup {
    #[prost(bytes, tag = "1")]
    pub(super) key: Vec<u8>,
    #[prost(bytes, tag = "2")]
    pub(super) client_nonce: Vec<u8>,
    #[prost(bytes, tag = "3")]
    pub(super) server_nonce: Vec<u8>,
}

#[derive(Message)]
pub(super) struct CodecVersion {
    #[prost(int32, required, tag = "1")]
    pub(super) alpha: i32,
    #[prost(int32, required, tag = "2")]
    pub(super) beta: i32,
    #[prost(bool, required, tag = "3")]
    pub(super) prefer_alpha: bool,
    #[prost(bool, optional, tag = "4")]
    pub(super) opus: Option<bool>,
}
