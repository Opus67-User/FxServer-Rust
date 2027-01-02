use super::*;
use crate::server::onesync::{replication::bits::Bits, world::DecoyAnim};

const HEAD_BITS: usize = 146;
const PROP_BITS: usize = 32 + 8 + 3 + 8;
const PROPS: usize = 6;
const COMPONENTS: usize = 12;
const DECORATIONS: usize = 56;

struct Component {
    drawable: usize,
    texture: Option<usize>,
    palette: Option<usize>,
    collection: Option<usize>,
}

pub(super) struct Look {
    head: NodeData,
    props: Vec<[usize; 4]>,
    components: [Option<Component>; COMPONENTS],
    skin: NodeData,
    anim: Option<NodeData>,
    face: NodeData,
}

fn take(bits: &mut Bits<'_>, len: usize) -> Option<NodeData> {
    let mut output = BitOutput::default();
    output.copy_from(bits, len)?;
    Some(finish(output))
}

pub(super) fn finish(output: BitOutput) -> NodeData {
    NodeData {
        bits: output.bytes,
        len: output.offset,
    }
}

pub(super) fn append(output: &mut BitOutput, node: &NodeData) {
    output
        .copy_from(&mut node.reader(), node.len)
        .expect("a whole node has all its bits");
}

fn optional(bits: &mut Bits<'_>, width: usize) -> Option<Option<usize>> {
    Some(match bits.read(1)? {
        0 => None,
        _ => Some(bits.read(width)?),
    })
}

fn skip_listed(
    bits: &mut Bits<'_>,
    flags: usize,
    mut skip: impl FnMut(&mut Bits<'_>) -> Option<()>,
) -> Option<()> {
    if bits.read(1)? != 0 {
        for _ in 0..bits.read(flags)?.count_ones() {
            skip(bits)?;
        }
    }
    Some(())
}

fn skip_skin(bits: &mut Bits<'_>) -> Option<()> {
    if bits.read(1)? != 0 {
        bits.skip(24 + 25)?;
        skip_listed(bits, 3, |bits| bits.skip(8))?;
        skip_listed(bits, 3, |bits| bits.skip(8))?;
        skip_listed(bits, 13, |bits| {
            bits.skip(24)?;
            optional(bits, 18).map(drop)
        })?;
        skip_listed(bits, 20, |bits| bits.skip(8))?;
        for width in [96, 32] {
            if bits.read(1)? != 0 {
                bits.skip(width)?;
            }
        }
    }
    if bits.read(1)? != 0 {
        bits.skip(DECORATIONS * 32)?;
        optional(bits, 32)?;
    }
    Some(())
}

fn skip_anim(bits: &mut Bits<'_>) -> Option<()> {
    bits.skip(32)?;
    let moves = bits.read(1)? != 0;
    bits.skip(1)?;
    if moves {
        bits.skip(1)?;
        let signals = bits.read(3)?.count_ones() as usize;
        bits.skip(signals * 41 + 64)
    } else if bits.read(1)? != 0 {
        optional(bits, 32 + 32 + 9 + 9 + 8).map(drop)
    } else {
        let mask = if bits.read(1)? == 0 { 32 } else { 0 };
        bits.skip(5 + mask + 64)
    }
}

impl Look {
    pub(super) fn read(node: &NodeData) -> Option<Self> {
        let mut bits = node.reader();
        let head = take(&mut bits, HEAD_BITS)?;
        let mut flags = head.reader();
        flags.skip(66)?;
        let helmet = flags.read(6)?;
        flags.skip(72)?;
        if helmet != 0 || flags.read(2)? != 0 {
            return None;
        }
        let mut props = Vec::new();
        for _ in 0..PROPS {
            let prop = [bits.read(32)?, bits.read(8)?, bits.read(3)?, bits.read(8)?];
            if prop[1] != 0 {
                props.push(prop);
            }
        }
        let mut components = [const { None }; COMPONENTS];
        if bits.read(1)? != 0 {
            let listed = bits.read(COMPONENTS)?;
            let width = 7 + bits.read(1)?;
            for (slot, component) in components.iter_mut().enumerate() {
                if listed & (1 << slot) != 0 {
                    *component = Some(Component {
                        drawable: bits.read(width)?,
                        texture: optional(&mut bits, 5)?,
                        palette: optional(&mut bits, 4)?,
                        collection: optional(&mut bits, 32)?,
                    });
                }
            }
        }
        let skin = between(node, &mut bits, skip_skin)?;
        let anim = if bits.read(1)? != 0 {
            Some(between(node, &mut bits, skip_anim)?)
        } else {
            None
        };
        let rest = bits.remaining();
        Some(Self {
            head,
            props,
            components,
            skin,
            anim,
            face: take(&mut bits, rest)?,
        })
    }

    pub(super) fn of_model(model: u32) -> Self {
        Self {
            head: node(&[(32, model as usize), (57, 0), (57, 0)]),
            props: Vec::new(),
            components: [const { None }; COMPONENTS],
            skin: node(&[(2, 0)]),
            anim: None,
            face: node(&[(4, 0)]),
        }
    }

    pub(super) fn write(&self) -> NodeData {
        let mut output = BitOutput::default();
        append(&mut output, &self.head);
        for [collection, drawable, anchor, texture] in &self.props {
            output.write(32, *collection);
            output.write(8, *drawable);
            output.write(3, *anchor);
            output.write(8, *texture);
        }
        for _ in self.props.len()..PROPS {
            output.write(PROP_BITS, 0);
        }
        let listed = self
            .components
            .iter()
            .enumerate()
            .filter(|(_, component)| component.is_some())
            .fold(0, |listed, (slot, _)| listed | 1 << slot);
        output.write(1, usize::from(listed != 0));
        if listed != 0 {
            output.write(COMPONENTS, listed);
            output.write(1, 1);
        }
        for component in self.components.iter().flatten() {
            output.write(8, component.drawable);
            for (width, value) in [
                (5, component.texture),
                (4, component.palette),
                (32, component.collection),
            ] {
                output.write(1, usize::from(value.is_some()));
                output.write(width * usize::from(value.is_some()), value.unwrap_or(0));
            }
        }
        append(&mut output, &self.skin);
        output.write(1, usize::from(self.anim.is_some()));
        if let Some(anim) = &self.anim {
            append(&mut output, anim);
        }
        append(&mut output, &self.face);
        finish(output)
    }

    pub(super) fn wear(&mut self, slot: u8, drawable: u8, texture: u8, collection: u32) {
        let some = |value: usize| (value != 0).then_some(value);
        self.components[usize::from(slot)] = Some(Component {
            drawable: drawable.into(),
            texture: some(texture.into()),
            palette: None,
            collection: some(collection as usize),
        });
    }

    pub(super) fn put_on(&mut self, slot: u8, prop: Option<(u8, u8)>, collection: u32) {
        let anchor = usize::from(slot) + 1;
        self.props.retain(|[_, _, known, _]| *known != anchor);
        if let Some((drawable, texture)) = prop
            && self.props.len() < PROPS
        {
            self.props.push([
                collection as usize,
                usize::from(drawable) + 1,
                anchor,
                usize::from(texture) + 1,
            ]);
            self.props.sort_by_key(|[_, _, anchor, _]| *anchor);
        }
    }

    pub(super) fn play(&mut self, anim: Option<(&DecoyAnim, usize)>) {
        self.anim = anim.map(|(anim, sequence)| {
            node(&[
                (32, anim.dictionary as usize),
                (4, 0),
                (5, sequence % 32),
                (32, anim.bones() as usize),
                (32, anim.clip as usize),
                (32, anim.flags as usize),
            ])
        });
    }
}

fn between(
    node: &NodeData,
    bits: &mut Bits<'_>,
    skip: impl FnOnce(&mut Bits<'_>) -> Option<()>,
) -> Option<NodeData> {
    let start = bits.position();
    skip(bits)?;
    let mut part = node.reader();
    part.skip(start)?;
    take(&mut part, bits.position() - start)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::server::onesync::world::DecoyWeapon;

    fn recorded(len: usize, text: &str) -> NodeData {
        let bits = (0..text.len())
            .step_by(2)
            .map(|at| u8::from_str_radix(&text[at..at + 2], 16).unwrap())
            .collect();
        NodeData { bits, len }
    }

    fn dressed(node: &NodeData, dress: impl Fn(&mut Look)) -> NodeData {
        let mut look = Look::read(node).unwrap();
        dress(&mut look);
        look.write()
    }

    #[test]
    fn looks_match_what_the_game_sends() {
        let plain = recorded(
            524,
            "705e61f20000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000fbb9ed9d8000000000",
        );
        let shirt = recorded(
            553,
            "705e61f2000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000c00416207ddcf6cec0000000000",
        );
        let jacket = recorded(
            585,
            "705e61f2000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000c0043a14936c40887ddcf6cec0000000000",
        );
        let bare = recorded(
            644,
            "705e61f2000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000c09408b9e5f59785420742926d88110fbb9ed9d8000000000",
        );
        let hat = recorded(
            644,
            "705e61f2000000000000000000000000000000000000018810000000000000000000000000000000000000000000000000000000000000000c09408b9e5f59785420742926d88110fbb9ed9d8000000000",
        );
        let face = recorded(
            737,
            "705e61f2000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000c09408b9e5f59785420742926d88115e5e4020200016042b6042a07ddcf6cec0000000000",
        );
        let waving = recorded(
            874,
            "705e61f2000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000c09408b9e5f59785420742926d88115e5e4020200016042b6042a0e833dabd807626486ba083fa72c000000c7eee7b6760000000000",
        );
        for node in [&plain, &shirt, &jacket, &bare, &hat, &face, &waving] {
            assert!(dressed(node, |_| ()) == *node);
        }
        assert!(dressed(&plain, |look| look.wear(11, 5, 2, 0)) == shirt);
        assert!(dressed(&plain, |look| look.wear(11, 14, 1, 0x24db_1022)) == jacket);
        assert!(dressed(&bare, |look| look.put_on(0, Some((5, 1)), 0)) == hat);
        assert!(dressed(&hat, |look| look.put_on(0, None, 0)) == bare);
        let anim = DecoyAnim {
            dictionary: 0xd067_b57b,
            clip: 0x820f_e9cb,
            flags: 49,
            blend_in: 8.0,
            blend_out: 8.0,
            start: 0.0,
        };
        assert!(dressed(&face, |look| look.play(Some((&anim, 1)))) == waving);
        assert!(dressed(&waving, |look| look.play(None)) == face);
        assert!(Look::read(&recorded(40, "0011223344")).is_none());
        assert!(Look::read(&Look::of_model(7).write()).is_some());
    }

    #[test]
    fn weapons_match_what_the_game_sends() {
        let pistol = recorded(115, "00011b06d5710e87fb43f5c4001000");
        let rifle = recorded(115, "000183bf02780e867ef8cfb0001000");
        let knife = recorded(82, "000199b507ea0c80002000");
        let hold = |node: &NodeData, name: &str| {
            let weapon = DecoyWeapon::known(crate::hash::rage_hash(name.bytes())).unwrap();
            ped_state::with_weapon(node, &weapon).unwrap()
        };
        assert!(hold(&knife, "weapon_pistol") == pistol);
        assert!(hold(&pistol, "weapon_carbinerifle") == rifle);
        assert!(hold(&rifle, "weapon_knife") == knife);
        assert!(DecoyWeapon::known(5).is_none());
        let sneaking = ped_state::with_stealth(&pistol, 13, true).unwrap();
        assert_eq!(sneaking.len, pistol.len + 32);
        assert!(ped_state::with_stealth(&sneaking, 13, false) == Some(pistol));
    }
}
