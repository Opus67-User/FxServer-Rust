use std::{io, sync::Arc};

pub use prost::Message;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

pub const VERSION: u16 = 0;
pub const AUDIO: u16 = 1;
pub const AUTHENTICATE: u16 = 2;
pub const PING: u16 = 3;
pub const REJECT: u16 = 4;
pub const SERVER_SYNC: u16 = 5;
pub const CHANNEL_REMOVE: u16 = 6;
pub const CHANNEL_STATE: u16 = 7;
pub const USER_REMOVE: u16 = 8;
pub const USER_STATE: u16 = 9;
pub const BAN_LIST: u16 = 10;
pub const CRYPT_SETUP: u16 = 15;
pub const VOICE_TARGET: u16 = 19;
pub const PERMISSION_QUERY: u16 = 20;
pub const CODEC_VERSION: u16 = 21;

const HEADER_SIZE: usize = 6;
const MAX_FRAME: usize = 8192;
const MAX_AUDIO: usize = 1024;
const OPUS: u8 = 4 << 5;

pub type Packet = Arc<[u8]>;

pub fn encode(kind: u16, message: impl Message) -> Packet {
    frame(kind, &message.encode_to_vec())
}

pub fn tunneled_audio(packet: &[u8]) -> Option<&[u8]> {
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
pub struct Frames {
    buffer: Vec<u8>,
}

impl Frames {
    pub async fn receive(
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

pub async fn send(stream: &mut (impl AsyncWrite + Unpin), packet: &[u8]) -> io::Result<()> {
    stream.write_all(packet).await?;
    stream.flush().await
}

pub struct RelayAudio {
    pub target: u8,
    pub full: Packet,
    pub unpositioned: Packet,
}

pub fn relay_audio(session: u32, data: &[u8]) -> Option<RelayAudio> {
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
pub struct Version {
    #[prost(uint32, tag = "1")]
    pub version: u32,
    #[prost(string, tag = "2")]
    pub release: String,
    #[prost(string, tag = "4")]
    pub os_version: String,
}

#[derive(Message)]
pub struct Authenticate {
    #[prost(string, tag = "1")]
    pub username: String,
    #[prost(string, repeated, tag = "3")]
    pub tokens: Vec<String>,
    #[prost(bool, tag = "5")]
    pub opus: bool,
}

#[derive(Message)]
pub struct Ping {
    #[prost(uint64, optional, tag = "1")]
    pub timestamp: Option<u64>,
    #[prost(uint32, optional, tag = "2")]
    pub good: Option<u32>,
}

#[derive(Message)]
pub struct Reject {
    #[prost(uint32, tag = "1")]
    pub kind: u32,
    #[prost(string, tag = "2")]
    pub reason: String,
}

#[derive(Message)]
pub struct ServerSync {
    #[prost(uint32, tag = "1")]
    pub session: u32,
    #[prost(uint32, tag = "2")]
    pub max_bandwidth: u32,
}

#[derive(Message)]
pub struct ChannelState {
    #[prost(uint32, optional, tag = "1")]
    pub channel_id: Option<u32>,
    #[prost(uint32, optional, tag = "2")]
    pub parent: Option<u32>,
    #[prost(string, tag = "3")]
    pub name: String,
    #[prost(bool, optional, tag = "8")]
    pub temporary: Option<bool>,
}

#[derive(Message, PartialEq)]
pub struct UserState {
    #[prost(uint32, optional, tag = "1")]
    pub session: Option<u32>,
    #[prost(uint32, optional, tag = "2")]
    pub actor: Option<u32>,
    #[prost(string, optional, tag = "3")]
    pub name: Option<String>,
    #[prost(uint32, optional, tag = "5")]
    pub channel_id: Option<u32>,
    #[prost(bool, optional, tag = "6")]
    pub mute: Option<bool>,
    #[prost(bool, optional, tag = "7")]
    pub deaf: Option<bool>,
    #[prost(bool, optional, tag = "9")]
    pub self_mute: Option<bool>,
    #[prost(bool, optional, tag = "10")]
    pub self_deaf: Option<bool>,
    #[prost(bytes, optional, tag = "12")]
    pub plugin_context: Option<Vec<u8>>,
    #[prost(uint32, repeated, packed = "false", tag = "21")]
    pub listening_channel_add: Vec<u32>,
    #[prost(uint32, repeated, packed = "false", tag = "22")]
    pub listening_channel_remove: Vec<u32>,
}

#[derive(Message)]
pub struct VoiceTarget {
    #[prost(uint32, tag = "1")]
    pub id: u32,
    #[prost(message, repeated, tag = "2")]
    pub targets: Vec<Target>,
}

#[derive(Clone, Message)]
pub struct Target {
    #[prost(uint32, repeated, packed = "false", tag = "1")]
    pub session: Vec<u32>,
    #[prost(uint32, optional, tag = "2")]
    pub channel_id: Option<u32>,
    #[prost(bool, tag = "5")]
    pub children: bool,
}

#[derive(Message)]
pub struct UserRemove {
    #[prost(uint32, required, tag = "1")]
    pub session: u32,
    #[prost(uint32, optional, tag = "2")]
    pub actor: Option<u32>,
    #[prost(string, optional, tag = "3")]
    pub reason: Option<String>,
    #[prost(bool, optional, tag = "4")]
    pub ban: Option<bool>,
}

#[derive(Message)]
pub struct BanList {
    #[prost(message, repeated, tag = "1")]
    pub bans: Vec<Ban>,
    #[prost(bool, optional, tag = "2")]
    pub query: Option<bool>,
}

#[derive(Clone, PartialEq, Message)]
pub struct Ban {
    #[prost(bytes, required, tag = "1")]
    pub address: Vec<u8>,
    #[prost(uint32, required, tag = "2")]
    pub mask: u32,
    #[prost(string, optional, tag = "3")]
    pub name: Option<String>,
    #[prost(string, optional, tag = "5")]
    pub reason: Option<String>,
}

#[derive(Message)]
pub struct ChannelRemove {
    #[prost(uint32, required, tag = "1")]
    pub channel_id: u32,
}

#[derive(Message)]
pub struct CryptSetup {
    #[prost(bytes, tag = "1")]
    pub key: Vec<u8>,
    #[prost(bytes, tag = "2")]
    pub client_nonce: Vec<u8>,
    #[prost(bytes, tag = "3")]
    pub server_nonce: Vec<u8>,
}

#[derive(Message)]
pub struct CodecVersion {
    #[prost(int32, required, tag = "1")]
    pub alpha: i32,
    #[prost(int32, required, tag = "2")]
    pub beta: i32,
    #[prost(bool, required, tag = "3")]
    pub prefer_alpha: bool,
    #[prost(bool, optional, tag = "4")]
    pub opus: Option<bool>,
}

#[derive(Clone, PartialEq, Message)]
pub struct PermissionQuery {
    #[prost(uint32, optional, tag = "1")]
    pub channel_id: Option<u32>,
    #[prost(uint32, optional, tag = "2")]
    pub permissions: Option<u32>,
    #[prost(bool, optional, tag = "3")]
    pub flush: Option<bool>,
}

impl PermissionQuery {
    pub fn reply(mut self, is_admin: bool) -> Packet {
        let regular = 0x0d0e;
        let extra = if is_admin { 0x0003_0030 } else { 0 };
        self.permissions = Some(regular | extra);
        encode(PERMISSION_QUERY, self)
    }
}

#[test]
fn permission_query_wire() {
    for (admin, bits) in [(false, 3342), (true, 199998)] {
        for input in [
            &[][..],
            &[8, 0, 24, 0],
            &[8, 42, 16, 0, 24, 1],
            &[8, 42, 16, 255, 255, 255, 255, 15],
        ] {
            let query = PermissionQuery::decode(input).unwrap();
            let packet = query.clone().reply(admin);
            assert_eq!(&packet[..2], &[0, 20]);
            assert_eq!(&packet[2..6], &((packet.len() - 6) as u32).to_be_bytes());
            let response = PermissionQuery::decode(&packet[6..]).unwrap();
            assert_eq!(response.channel_id, query.channel_id);
            assert_eq!(response.flush, query.flush);
            assert_eq!(response.permissions, Some(bits));
        }
    }
}
