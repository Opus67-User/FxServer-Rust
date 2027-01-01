use super::{
    BitOutput, Bits, CREATE, EntityFlags, GTA_NODES, Health, MAX_TREE_BITS, Node, NodeData,
    NodeKind, PlayerSync, Schema, SyncTree, TrainState, UPDATE, VehicleAppearance, codec,
};

impl SyncTree {
    pub(super) fn new(
        schema: impl Into<Schema>,
        payload: &[u8],
        extended_ids: bool,
    ) -> Option<Self> {
        let mut tree = Self {
            extended_ids,
            ..Self::empty(schema)
        };
        tree.apply(CREATE, payload)?;
        if tree.redm.is_none() {
            tree.nodes[0].as_ref().filter(|data| data.len != 0)?;
        }
        Some(tree)
    }

    pub(super) fn empty(schema: impl Into<Schema>) -> Self {
        let Schema { root, redm } = schema.into();
        Self {
            schema: root,
            redm,
            nodes: vec![None; redm.map_or(GTA_NODES, |tree| tree.node_count())].into(),
            extended_ids: false,
            health: Health::default(),
            flags: EntityFlags::default(),
            appearance: VehicleAppearance::default(),
            player_sync: PlayerSync::default(),
            train: TrainState::default(),
        }
    }

    pub(super) fn apply(&mut self, mode: u8, payload: &[u8]) -> Option<u64> {
        if payload.is_empty() {
            return Some(0);
        }
        let mut reader = Bits::new(payload);
        let additional = mode == UPDATE && reader.read(1)? != 0;
        if self.redm.is_some() {
            reader.skip(1)?;
        }
        let mut fields = Vec::new();
        self.schema.parse(
            &mut reader,
            mode,
            additional,
            codec::id_width(self.extended_ids),
            &mut fields,
        )?;
        let changed = fields
            .iter()
            .fold(0, |changed, field| changed | 1_u64 << field.index);
        let kept = self.nodes.iter().enumerate().filter_map(|(index, node)| {
            node.as_ref()
                .filter(|_| changed & (1 << index) == 0)
                .map(|node| node.len)
        });
        if kept.sum::<usize>() + fields.iter().map(|field| field.len).sum::<usize>() > MAX_TREE_BITS
        {
            return None;
        }
        for Field {
            index,
            position,
            len,
        } in fields
        {
            let node = &mut self.nodes[index];
            if len == 0 {
                *node = None;
                continue;
            }
            let mut bytes = node.take().map(|node| node.bits).unwrap_or_default();
            bytes.clear();
            bytes.reserve_exact(len.div_ceil(8));
            let mut output = BitOutput { bytes, offset: 0 };
            let mut source = Bits::new(payload);
            source.skip(position)?;
            output.copy_from(&mut source, len)?;
            *node = Some(NodeData {
                bits: output.bytes,
                len,
            });
        }
        Some(changed)
    }

    pub(super) fn encode(&self, mode: u8, first: bool) -> Option<Vec<u8>> {
        self.encode_nodes(mode, first, u64::MAX)
    }

    pub(super) fn encode_creation(&self) -> [Option<Vec<u8>>; 2] {
        [self.encode(CREATE, false), self.encode(UPDATE, true)]
    }

    pub(super) fn encode_nodes(&self, mode: u8, first: bool, selected: u64) -> Option<Vec<u8>> {
        let sizes = self.nodes.iter().enumerate().filter_map(|(index, node)| {
            node.as_ref()
                .filter(|_| selected & (1 << index) != 0)
                .map(|node| node.bits.len())
        });
        let mut writer = BitOutput {
            bytes: Vec::with_capacity(sizes.sum::<usize>() + self.nodes.len()),
            offset: 0,
        };
        if mode == UPDATE {
            writer.write(1, 1);
        }
        if self.redm.is_some() {
            writer.write(1, 0);
        }
        let wrote = self
            .schema
            .emit(&mut writer, mode, first, &self.nodes, selected);
        wrote.then_some(writer.bytes)
    }
}

struct Field {
    index: usize,
    position: usize,
    len: usize,
}

impl Node {
    fn parse(
        &self,
        reader: &mut Bits<'_>,
        mode: u8,
        additional: bool,
        node_length_bits: usize,
        fields: &mut Vec<Field>,
    ) -> Option<()> {
        if self.modes & mode == 0 || (self.additional && !additional) {
            return Some(());
        }
        if self.gate & mode != 0 && reader.read(1)? == 0 {
            return Some(());
        }
        match self.kind {
            NodeKind::Group(children) => {
                for child in children {
                    child.parse(reader, mode, additional, node_length_bits, fields)?;
                }
            }
            NodeKind::Data(index) => {
                let len = reader.read(node_length_bits)?;
                fields.push(Field {
                    index,
                    position: reader.position(),
                    len,
                });
                reader.skip(len)?;
            }
        }
        Some(())
    }

    fn emit(
        &self,
        output: &mut BitOutput,
        mode: u8,
        first: bool,
        nodes: &[Option<NodeData>],
        selected: u64,
    ) -> bool {
        if self.modes & mode == 0 || (self.additional && mode == CREATE) {
            return false;
        }
        match self.kind {
            NodeKind::Group(children) => {
                if self.gate & mode != 0 {
                    output.write(1, 1);
                }
                let mut wrote = false;
                for child in children {
                    wrote |= child.emit(output, mode, first, nodes, selected);
                }
                wrote
            }
            NodeKind::Data(index) => {
                let data = nodes[index]
                    .as_ref()
                    .filter(|_| (!first || self.additional) && selected & (1_u64 << index) != 0);
                if self.gate & mode != 0 {
                    output.write(1, usize::from(data.is_some()));
                }
                let Some(data) = data else {
                    return false;
                };
                let mut reader = Bits::new(&data.bits);
                let available = data.len.min(reader.remaining());
                output
                    .copy_from(&mut reader, available)
                    .expect("bounded node length");
                if available < data.len {
                    output.offset += data.len - available;
                    output.bytes.resize(output.offset.div_ceil(8), 0);
                }
                true
            }
        }
    }
}
