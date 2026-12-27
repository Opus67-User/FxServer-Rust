use super::{
    BitOutput, Bits, CREATE, EntityFlags, Health, MAX_TREE_BITS, NODE_COUNT, Node, NodeData,
    NodeKind, PlayerSync, SyncTree, TrainState, UPDATE, VehicleAppearance, codec::WireFormat, rdr3,
};

pub(super) fn node_count(format: WireFormat) -> usize {
    if format == WireFormat::Rdr3 {
        rdr3::NODE_COUNT
    } else {
        NODE_COUNT
    }
}

impl SyncTree {
    pub(super) fn new(schema: &'static Node, payload: &[u8], format: WireFormat) -> Option<Self> {
        let mut tree = Self {
            format,
            nodes: vec![None; node_count(format)].into_boxed_slice(),
            ..Self::empty(schema)
        };
        tree.apply(CREATE, payload)?;
        if format == WireFormat::Rdr3 {
            tree.nodes.iter().flatten().next()?;
        } else {
            tree.nodes[0].as_ref().filter(|data| data.len != 0)?;
        }
        Some(tree)
    }

    pub(super) fn empty(schema: &'static Node) -> Self {
        Self {
            schema,
            nodes: vec![None; NODE_COUNT].into_boxed_slice(),
            format: WireFormat::Standard,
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
        let mut next = self.nodes.clone();
        let changed = self.schema.parse(
            &mut reader,
            mode,
            additional,
            self.format.id_width(),
            &mut next,
        )?;
        if next.iter().flatten().map(|node| node.len).sum::<usize>() > MAX_TREE_BITS {
            return None;
        }
        self.nodes = next;
        Some(changed)
    }

    pub(super) fn encode(&self, mode: u8, first: bool) -> Option<Vec<u8>> {
        self.encode_nodes(mode, first, u64::MAX)
    }

    pub(super) fn encode_nodes(&self, mode: u8, first: bool, selected: u64) -> Option<Vec<u8>> {
        let mut writer = BitOutput::default();
        if mode == UPDATE {
            writer.write(1, 1);
        }
        let wrote = self
            .schema
            .emit(&mut writer, mode, first, &self.nodes, selected);
        wrote.then_some(writer.bytes)
    }
}

impl Node {
    fn parse(
        &self,
        reader: &mut Bits<'_>,
        mode: u8,
        additional: bool,
        node_length_bits: usize,
        nodes: &mut [Option<NodeData>],
    ) -> Option<u64> {
        if self.modes & mode == 0 || (self.additional && !additional) {
            return Some(0);
        }
        if self.gate & mode != 0 && reader.read(1)? == 0 {
            return Some(0);
        }
        let mut changed = 0;
        match self.kind {
            NodeKind::Group(children) => {
                for child in children {
                    changed |= child.parse(reader, mode, additional, node_length_bits, nodes)?;
                }
            }
            NodeKind::Data(index) => {
                changed |= 1_u64 << index;
                let len = reader.read(node_length_bits)?;
                let mut output = BitOutput::default();
                output.copy_from(reader, len)?;
                nodes[index] = (len != 0).then_some(NodeData {
                    bits: output.bytes,
                    len,
                });
            }
        }
        Some(changed)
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
                    .filter(|_| (!first || self.additional) && selected & (1 << index) != 0);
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
