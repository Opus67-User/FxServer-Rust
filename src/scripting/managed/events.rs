use std::{
    cell::RefCell,
    collections::HashMap,
    io::Read,
    rc::{Rc, Weak},
};

use anyhow::{Context, Result, ensure};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use mlua::{Function, Lua};
use rmpv::Value as Message;

use super::super::StartedResource;

const MAX_COLLECTION: usize = 4096;
const MAX_DEPTH: usize = 16;
const MAX_FRAME: usize = 24576;

#[derive(Default)]
pub(in crate::scripting) struct Routes {
    subscribers: RefCell<HashMap<Vec<u8>, Vec<Weak<StartedResource>>>>,
}

impl Routes {
    pub(super) fn subscribe(&self, resource: &Rc<StartedResource>, name: String) -> Result<()> {
        ensure!(
            !name.is_empty() && name.len() <= 1024 && !name.contains('\0'),
            "invalid managed network event name"
        );
        if !name.starts_with("vMenu.Enhanced:NetBridge:") {
            self.subscribers
                .borrow_mut()
                .entry(name.into_bytes())
                .or_default()
                .push(Rc::downgrade(resource));
        }
        Ok(())
    }

    pub(in crate::scripting) fn unregister(&self, resource: &str) {
        self.subscribers.borrow_mut().retain(|_, entries| {
            entries.retain(|entry| entry.upgrade().is_some_and(|r| r.name.as_ref() != resource));
            !entries.is_empty()
        });
    }

    pub(in crate::scripting) fn deliver(&self, name: &[u8], payload: &[u8], source: u32) {
        let routes = self.subscribers.borrow();
        let Some(entries) = routes.get(name) else {
            return;
        };
        let Ok(frame) = network_frame(name, payload) else {
            return;
        };
        let frame = format!("@{source}:{frame}");
        for resource in entries.iter().filter_map(Weak::upgrade) {
            if resource.active.get()
                && let Ok(mut managed) = resource.managed.try_borrow_mut()
                && let Some(host) = managed.as_mut()
                && !host.enqueue(&frame)
            {
                crate::console::error!("Managed network event queue full for {:?}", resource.name);
            }
        }
    }
}

fn network_frame(name: &[u8], mut payload: &[u8]) -> Result<String> {
    ensure!(
        payload.len() <= MAX_FRAME,
        "managed event payload too large"
    );
    let Message::Array(args) =
        rmpv::decode::read_value_with_max_depth(&mut payload, MAX_DEPTH * 2 + 6)?
    else {
        anyhow::bail!("managed event requires an array");
    };
    ensure!(
        payload.is_empty() && args.len() <= 64,
        "invalid managed event arguments"
    );
    let mut buffer = Vec::new();
    write_string(&mut buffer, name)?;
    buffer.push(args.len() as u8);
    for value in args {
        write_value(&mut buffer, value, 0)?;
    }
    Ok(STANDARD.encode(buffer))
}

fn write_string(buffer: &mut Vec<u8>, bytes: &[u8]) -> Result<()> {
    ensure!(bytes.len() <= 8192, "managed event string too long");
    std::str::from_utf8(bytes)?;
    if bytes.len() >= 128 {
        buffer.push(bytes.len() as u8 | 128);
        buffer.push((bytes.len() >> 7) as u8);
    } else {
        buffer.push(bytes.len() as u8);
    }
    buffer.extend_from_slice(bytes);
    Ok(())
}

pub(super) fn write_value(buffer: &mut Vec<u8>, value: Message, depth: usize) -> Result<()> {
    ensure!(depth <= MAX_DEPTH, "managed event nested too deeply");
    match value {
        Message::Nil => buffer.push(0),
        Message::String(text) => {
            buffer.push(1);
            write_string(buffer, text.as_bytes())?;
        }
        Message::Integer(number) => {
            let number = number.as_i64().context("managed integer out of range")?;
            if let Ok(number) = i32::try_from(number) {
                buffer.push(2);
                buffer.extend(number.to_le_bytes());
            } else {
                buffer.push(6);
                buffer.extend(number.to_le_bytes());
            }
        }
        Message::Boolean(flag) => buffer.extend([3, u8::from(flag)]),
        Message::F64(number) => {
            buffer.push(4);
            buffer.extend(number.to_le_bytes());
        }
        Message::F32(number) => {
            buffer.push(5);
            buffer.extend(number.to_le_bytes());
        }
        Message::Array(items) => {
            ensure!(items.len() <= MAX_COLLECTION, "managed array too large");
            buffer.push(7);
            buffer.extend((items.len() as u16).to_le_bytes());
            for item in items {
                write_value(buffer, item, depth + 1)?;
            }
        }
        Message::Map(map) => {
            ensure!(map.len() <= MAX_COLLECTION, "managed map too large");
            buffer.push(8);
            buffer.extend((map.len() as u16).to_le_bytes());
            for (key, value) in map {
                write_string(
                    buffer,
                    key.as_str()
                        .context("managed map requires string keys")?
                        .as_bytes(),
                )?;
                write_value(buffer, value, depth + 1)?;
            }
        }
        Message::Binary(bytes) => {
            ensure!(bytes.len() <= MAX_FRAME, "managed binary too large");
            buffer.push(9);
            buffer.extend((bytes.len() as u16).to_le_bytes());
            buffer.extend(bytes);
        }
        Message::Ext(_, _) => anyhow::bail!("unsupported managed event extension"),
    }
    ensure!(buffer.len() <= MAX_FRAME, "managed event frame too large");
    Ok(())
}

fn string(input: &mut &[u8]) -> Result<String> {
    let mut length = 0;
    for shift in (0..=21).step_by(7) {
        let byte = read::<1>(input)?[0];
        length |= usize::from(byte & 127) << shift;
        if byte < 128 {
            let text = input
                .split_off(..length)
                .context("truncated event string")?;
            return Ok(std::str::from_utf8(text)?.to_owned());
        }
    }
    anyhow::bail!("invalid string length")
}

fn read<const N: usize>(input: &mut &[u8]) -> Result<[u8; N]> {
    let mut bytes = [0; N];
    input.read_exact(&mut bytes)?;
    Ok(bytes)
}

pub(super) fn read_value(input: &mut &[u8], depth: usize) -> Result<Message> {
    ensure!(depth <= MAX_DEPTH, "managed event nested too deeply");
    let tag = read::<1>(input)?[0];
    Ok(match tag {
        0 => Message::Nil,
        1 => string(input)?.into(),
        2 => i32::from_le_bytes(read(input)?).into(),
        3 => (read::<1>(input)?[0] != 0).into(),
        4 => f64::from_le_bytes(read(input)?).into(),
        5 => f32::from_le_bytes(read(input)?).into(),
        6 => i64::from_le_bytes(read(input)?).into(),
        7 | 8 => {
            let len = usize::from(u16::from_le_bytes(read(input)?));
            ensure!(
                len <= MAX_COLLECTION && len <= input.len(),
                "invalid managed collection length"
            );
            if tag == 7 {
                Message::Array(
                    (0..len)
                        .map(|_| read_value(input, depth + 1))
                        .collect::<Result<_>>()?,
                )
            } else {
                Message::Map(
                    (0..len)
                        .map(|_| Ok((string(input)?.into(), read_value(input, depth + 1)?)))
                        .collect::<Result<_>>()?,
                )
            }
        }
        9 => {
            let len = usize::from(u16::from_le_bytes(read(input)?));
            Message::Binary(
                input
                    .split_off(..len)
                    .context("invalid managed binary length")?
                    .to_vec(),
            )
        }
        _ => anyhow::bail!("invalid client event argument"),
    })
}

pub(super) fn client_event(lua: &Lua, data: &str) -> Result<()> {
    let mut fields = data.split(':');
    let target = fields.next().context("missing player")?.parse::<i32>()?;
    let speed = fields.next().context("missing event speed")?;
    let frame = STANDARD.decode(fields.next().context("missing client event")?)?;
    let mut input = frame.as_slice();
    let name = string(&mut input)?;
    let count = read::<1>(&mut input)?[0];
    let mut payload = Vec::new();
    rmp::encode::write_array_len(&mut payload, count.into())?;
    for _ in 0..count {
        rmpv::encode::write_value(&mut payload, &read_value(&mut input, 0)?)?;
    }
    ensure!(input.is_empty(), "trailing client event data");
    let data = lua.create_string(&payload)?;
    if speed.is_empty() {
        lua.globals()
            .raw_get::<Function>("TriggerClientEventInternal")?
            .call::<()>((name, target, data, payload.len()))?;
    } else {
        lua.globals()
            .raw_get::<Function>("TriggerLatentClientEventInternal")?
            .call::<()>((name, target, data, payload.len(), speed.parse::<i32>()?))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn encode(value: Message) -> Result<Vec<u8>> {
        let mut bytes = Vec::new();
        rmpv::encode::write_value(&mut bytes, &Message::Array(vec![value]))?;
        Ok(bytes)
    }

    #[test]
    fn managed_event_roundtrips_nested_payloads_and_binary() -> Result<()> {
        let value = Message::Map(vec![
            ("bytes".into(), Message::Binary(vec![0, 0xff, 1])),
            ("empty".into(), Message::Map(Vec::new())),
            (
                "list".into(),
                Message::Array(vec![
                    Message::Array(Vec::new()),
                    Message::Nil,
                    true.into(),
                    (-7).into(),
                    i64::MAX.into(),
                    2.5f32.into(),
                    1.25f64.into(),
                    "ő\0".repeat(200).into(),
                ]),
            ),
        ]);
        let data = STANDARD.decode(network_frame(b"test", &encode(value.clone())?)?)?;
        let mut input = data.as_slice();
        assert_eq!(string(&mut input)?, "test");
        assert_eq!(read::<1>(&mut input)?, [1]);
        assert_eq!(read_value(&mut input, 0)?, value);
        assert!(input.is_empty());
        Ok(())
    }

    #[test]
    fn managed_event_rejects_malformed_and_oversized_input() -> Result<()> {
        for payload in [
            vec![0x90, 0x90],
            vec![0x80],
            vec![0x91, 0xc4, 2, 0],
            vec![0x91, 0xa1, 0xff],
            encode(Message::Ext(10, vec![1]))?,
            encode(Message::Map(vec![(1.into(), 2.into())]))?,
            encode(Message::Array(vec![Message::Nil; MAX_COLLECTION + 1]))?,
            encode(Message::Binary(vec![0; MAX_FRAME]))?,
            encode((0..MAX_DEPTH + 1).fold(Message::Nil, |inner, _| Message::Array(vec![inner])))?,
        ] {
            assert!(network_frame(b"test", &payload).is_err());
        }
        for mut truncated in [&[7, 5, 0][..], &[8, 1, 0, 1], &[9, 1, 0], &[1, 0x80], &[10]] {
            assert!(read_value(&mut truncated, 0).is_err());
        }
        Ok(())
    }
}
