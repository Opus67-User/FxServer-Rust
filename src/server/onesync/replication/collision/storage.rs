use super::{Bounds, Point, Triangle};
use anyhow::{Context, Result, ensure};
use std::{
    fs::File,
    io::{BufReader, Read, Seek, SeekFrom},
    path::Path,
};

pub(super) const RAW: &[u8; 8] = b"FXLOS001";
pub(super) const PACKED: &[u8; 8] = b"FXLOS002";
pub(super) const PACKED_BLOCK: usize = 512;
pub(super) const PACKED_HEADER: usize = 20;
pub(super) const BLOCK_HEADER: usize = 26;
pub(super) const MAX_DECODED: usize = PACKED_BLOCK * (3 * 12 + 6);
const RAW_BLOCK: usize = 256;
const RECORD_BYTES: usize = 40;
const MAX_TRIANGLES: usize = 100_000_000;
const SEE_THROUGH: u16 = 1 << 2;
const MAX_COORDINATE: f32 = 100_000.;

pub(super) struct Block {
    pub(super) bounds: Bounds,
    offset: u64,
    checksum: u32,
    bytes: u16,
    triangles: u16,
}

pub(super) struct Storage {
    file: File,
    packed: bool,
    buffer: Vec<u8>,
    decoded: Vec<u8>,
    vertices: Vec<Point>,
    pub(super) triangles: Vec<Triangle>,
}

pub(super) fn open_file(path: &Path) -> Result<File> {
    ensure!(
        path.symlink_metadata()?.is_file(),
        "expected a regular collision file"
    );
    let mut options = File::options();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        const SHARE_READ_DELETE: u32 = 1 | 4;
        options.share_mode(SHARE_READ_DELETE);
    }
    Ok(options.open(path)?)
}

pub(super) fn header(reader: &mut impl Read) -> Result<([u8; 8], usize)> {
    let mut magic = [0; 8];
    let mut count = [0; 4];
    reader.read_exact(&mut magic)?;
    reader.read_exact(&mut count)?;
    let count = u32::from_le_bytes(count) as usize;
    ensure!(
        (1..=MAX_TRIANGLES).contains(&count),
        "invalid surface count"
    );
    Ok((magic, count))
}

fn opaque(material: u8, flags: u16) -> bool {
    flags & SEE_THROUGH == 0
        && matches!(
            material,
            0..=45 | 47..=49 | 53..=60 | 63 | 66..=79 | 81..=88 | 92..=110 | 114
                | 116..=118 | 124 | 132..=134 | 145 | 174..=175 | 177..=179 | 181..=182
        )
}

fn decode_raw(records: &[u8], triangles: &mut Vec<Triangle>) -> Result<()> {
    for record in records.as_chunks::<RECORD_BYTES>().0 {
        let mut triangle = [[0.; 3]; 3];
        let (coordinates, _) = record[4..].as_chunks::<4>();
        for (coordinate, &bytes) in triangle.iter_mut().flatten().zip(coordinates) {
            *coordinate = f32::from_le_bytes(bytes);
        }
        ensure!(
            record[1] == 0 && triangle.iter().flatten().all(|v| v.abs() <= MAX_COORDINATE),
            "invalid collision record"
        );
        if opaque(record[0], u16::from_le_bytes([record[2], record[3]])) {
            triangles.push(triangle);
        }
    }
    Ok(())
}

pub(super) fn raw_blocks(
    reader: &mut BufReader<File>,
    count: usize,
    mut visit: impl FnMut(Block, &[Triangle]) -> Result<()>,
) -> Result<usize> {
    ensure!(
        reader.get_ref().metadata()?.len() == 12 + count as u64 * RECORD_BYTES as u64,
        "invalid raw collision file length"
    );
    let mut records = vec![0; RAW_BLOCK * RECORD_BYTES];
    let mut triangles = Vec::with_capacity(RAW_BLOCK);
    let mut opaque_count = 0;
    for first in (0..count).step_by(RAW_BLOCK) {
        let data = &mut records[..(count - first).min(RAW_BLOCK) * RECORD_BYTES];
        reader.read_exact(data)?;
        triangles.clear();
        decode_raw(data, &mut triangles)
            .with_context(|| format!("decoding collision records starting at {first}"))?;
        if !triangles.is_empty() {
            opaque_count += triangles.len();
            visit(
                Block {
                    bounds: Bounds::around(&triangles),
                    offset: 12 + first as u64 * RECORD_BYTES as u64,
                    checksum: crc32fast::hash(data),
                    bytes: data.len() as u16,
                    triangles: triangles.len() as u16,
                },
                &triangles,
            )?;
        }
    }
    Ok(opaque_count)
}

fn packed_blocks(reader: &mut BufReader<File>, count: usize) -> Result<(Vec<Block>, usize)> {
    let mut solid = [0; 4];
    let mut expected = [0; 4];
    reader.read_exact(&mut solid)?;
    reader.read_exact(&mut expected)?;
    let opaque_count = u32::from_le_bytes(solid) as usize;
    ensure!(opaque_count <= count, "invalid packed triangle count");
    let length = reader.get_ref().metadata()?.len();
    let pages = opaque_count.div_ceil(PACKED_BLOCK);
    let minimum = PACKED_HEADER + pages * (BLOCK_HEADER + 1);
    ensure!(length >= minimum as u64, "truncated collision directory");
    let mut blocks = Vec::with_capacity(pages);
    let mut data = vec![0; lz4_flex::block::get_maximum_output_size(MAX_DECODED)];
    let mut digest = crc32fast::Hasher::new();
    let mut offset = PACKED_HEADER as u64;
    for first in (0..opaque_count).step_by(PACKED_BLOCK) {
        let mut meta = [0; BLOCK_HEADER];
        reader.read_exact(&mut meta)?;
        let value = |i: usize| f32::from_le_bytes(meta[4 * i..4 * i + 4].try_into().unwrap());
        let bounds = Bounds {
            min: std::array::from_fn(value),
            max: std::array::from_fn(|i| value(i + 3)),
        };
        let bytes = u16::from_le_bytes([meta[24], meta[25]]);
        ensure!(
            (0..3).all(|i| -MAX_COORDINATE <= bounds.min[i]
                && bounds.min[i] <= bounds.max[i]
                && bounds.max[i] <= MAX_COORDINATE)
                && (1..=data.len()).contains(&usize::from(bytes)),
            "invalid collision block at {offset}"
        );
        let body = &mut data[..usize::from(bytes)];
        reader.read_exact(body)?;
        digest.update(&meta);
        digest.update(body);
        offset += BLOCK_HEADER as u64;
        blocks.push(Block {
            bounds,
            offset,
            checksum: crc32fast::hash(body),
            bytes,
            triangles: (opaque_count - first).min(PACKED_BLOCK) as u16,
        });
        offset += u64::from(bytes);
    }
    digest.update(&(count as u32).to_le_bytes());
    digest.update(&solid);
    ensure!(
        offset == length && digest.finalize().to_le_bytes() == expected,
        "corrupt packed collision file"
    );
    Ok((blocks, opaque_count))
}

impl Storage {
    pub(super) fn open(root: &Path) -> Result<(Self, Vec<Block>)> {
        let path = root.canonicalize()?.join("fog-of-war.bin");
        ensure!(
            path.canonicalize()? == path,
            "expected fog-of-war.bin inside the server root"
        );
        let file = open_file(&path).with_context(|| format!("opening {}", path.display()))?;
        let mut reader = BufReader::with_capacity(256 * 1024, file);
        let (magic, count) = header(&mut reader)?;
        let (blocks, opaque_count) = if &magic == PACKED {
            packed_blocks(&mut reader, count)?
        } else {
            ensure!(&magic == RAW, "unrecognized collision format");
            let mut blocks = Vec::with_capacity(count.div_ceil(RAW_BLOCK));
            let opaque = raw_blocks(&mut reader, count, |block, _| {
                blocks.push(block);
                Ok(())
            })?;
            (blocks, opaque)
        };
        if crate::console::styled() {
            crate::console::line(
                "fog of war",
                format_args!(
                    "^2Ready^7   /   {:.2}M triangles   /   {} blocks",
                    opaque_count as f64 / 1_000_000.0,
                    blocks.len()
                ),
                false,
            );
        } else {
            crate::console::info!(
                "Fog of war indexed {opaque_count} opaque triangles from {count} surfaces in {} blocks",
                blocks.len()
            );
        }
        let source = Self {
            file: reader.into_inner(),
            packed: &magic == PACKED,
            buffer: Vec::new(),
            decoded: Vec::new(),
            vertices: Vec::new(),
            triangles: Vec::new(),
        };
        Ok((source, blocks))
    }

    pub(super) fn block_size(&self) -> usize {
        if self.packed { PACKED_BLOCK } else { RAW_BLOCK }
    }

    pub(super) fn read(&mut self, block: &Block) -> Result<()> {
        self.buffer.resize(usize::from(block.bytes), 0);
        self.file.seek(SeekFrom::Start(block.offset))?;
        self.file.read_exact(&mut self.buffer)?;
        ensure!(
            crc32fast::hash(&self.buffer) == block.checksum,
            "collision file changed after startup"
        );
        self.triangles.clear();
        if self.packed {
            self.decode_packed(block)?;
        } else {
            decode_raw(&self.buffer, &mut self.triangles)?;
        }
        ensure!(
            self.triangles.len() == usize::from(block.triangles),
            "collision triangle count changed"
        );
        Ok(())
    }

    fn decode_packed(&mut self, block: &Block) -> Result<()> {
        self.decoded.resize(MAX_DECODED, 0);
        let size = lz4_flex::block::decompress_into(&self.buffer, &mut self.decoded)?;
        let indices = usize::from(block.triangles) * 3;
        let coords = size.checked_sub(indices * 2).context("missing indices")?;
        let points = coords / 12;
        ensure!(
            coords.is_multiple_of(12) && (1..=indices).contains(&points),
            "invalid packed vertices"
        );
        let (values, ids) = self.decoded[..size].split_at(coords);
        self.vertices.clear();
        for i in 0..points {
            let p = std::array::from_fn(|axis| {
                f32::from_le_bytes(std::array::from_fn(|byte| {
                    values[(4 * axis + byte) * points + i]
                }))
            });
            ensure!(
                (0..3).all(|j| block.bounds.min[j] <= p[j] && p[j] <= block.bounds.max[j]),
                "vertex outside block"
            );
            self.vertices.push(p);
        }
        let vertex = |i| {
            let index = u16::from_le_bytes([ids[i], ids[indices + i]]);
            self.vertices
                .get(usize::from(index))
                .copied()
                .context("invalid packed vertex index")
        };
        for i in (0..indices).step_by(3) {
            self.triangles
                .push([vertex(i)?, vertex(i + 1)?, vertex(i + 2)?]);
        }
        Ok(())
    }
}
