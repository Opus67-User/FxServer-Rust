use std::borrow::Cow;

use rmp::Marker;

use super::{FUNCTION_REF, LOCAL_FUNCTION_REF};

fn length(bytes: &[u8], position: &mut usize, size: usize) -> Option<usize> {
    let field = bytes.get(*position..*position + size)?;
    *position += size;
    Some(
        field
            .iter()
            .fold(0, |length, byte| length << 8 | usize::from(*byte)),
    )
}

fn positions(bytes: &[u8]) -> Vec<usize> {
    let mut found = Vec::new();
    let mut position = 0;
    let mut remaining = 1_usize;
    while remaining > 0 {
        remaining -= 1;
        let Some(&tag) = bytes.get(position) else {
            break;
        };
        position += 1;
        let mut field = |size| length(bytes, &mut position, size);
        let (skip, children, extension) = match Marker::from_u8(tag) {
            Marker::U8 | Marker::I8 => (Some(1), 0, false),
            Marker::U16 | Marker::I16 => (Some(2), 0, false),
            Marker::U32 | Marker::I32 | Marker::F32 => (Some(4), 0, false),
            Marker::U64 | Marker::I64 | Marker::F64 => (Some(8), 0, false),
            Marker::FixStr(size) => (Some(usize::from(size)), 0, false),
            Marker::Str8 | Marker::Bin8 => (field(1), 0, false),
            Marker::Str16 | Marker::Bin16 => (field(2), 0, false),
            Marker::Str32 | Marker::Bin32 => (field(4), 0, false),
            Marker::FixArray(count) => (Some(0), usize::from(count), false),
            Marker::Array16 => (Some(0), field(2).unwrap_or(0), false),
            Marker::Array32 => (Some(0), field(4).unwrap_or(0), false),
            Marker::FixMap(count) => (Some(0), usize::from(count) * 2, false),
            Marker::Map16 => (Some(0), field(2).unwrap_or(0) * 2, false),
            Marker::Map32 => (Some(0), field(4).unwrap_or(0) * 2, false),
            Marker::FixExt1 => (Some(1), 0, true),
            Marker::FixExt2 => (Some(2), 0, true),
            Marker::FixExt4 => (Some(4), 0, true),
            Marker::FixExt8 => (Some(8), 0, true),
            Marker::FixExt16 => (Some(16), 0, true),
            Marker::Ext8 => (field(1), 0, true),
            Marker::Ext16 => (field(2), 0, true),
            Marker::Ext32 => (field(4), 0, true),
            _ => (Some(0), 0, false),
        };
        let Some(skip) = skip else {
            break;
        };
        if extension {
            let kind = bytes.get(position).map(|kind| *kind as i8);
            position += 1;
            if skip > 0 && matches!(kind, Some(FUNCTION_REF | LOCAL_FUNCTION_REF)) {
                found.push(position);
            }
        }
        position += skip;
        remaining = remaining.saturating_add(children);
    }
    found.retain(|position| *position < bytes.len());
    found
}

pub(in crate::scripting) fn detach_references(payload: &[u8]) -> Cow<'_, [u8]> {
    let positions = positions(payload);
    if positions.is_empty() {
        return Cow::Borrowed(payload);
    }
    let mut payload = payload.to_vec();
    for position in positions {
        payload[position] = 0;
    }
    Cow::Owned(payload)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clears_only_function_references_in_client_payloads() {
        let plain = b"\x94\xa3a\0b\xc0\x81\xa5ready\xc3\xd4\x15\x07";
        assert!(matches!(detach_references(plain), Cow::Borrowed(_)));
        let nested = b"\x92\x81\xa2cb\xc7\x05\x0aa:1:2\xd6\x0bb:1:";
        let cleared = b"\x92\x81\xa2cb\xc7\x05\x0a\0:1:2\xd6\x0b\0:1:";
        assert_eq!(detach_references(nested).as_ref(), cleared);
        for damaged in [
            b"\xdd\xff\xff\xff\xff".as_slice(),
            b"\xc7\x05",
            b"\xc7\x05\x0a",
            b"",
        ] {
            assert_eq!(detach_references(damaged).as_ref(), damaged);
        }
    }
}
