use super::storage::{
    BLOCK_HEADER, Block, MAX_DECODED, PACKED, PACKED_BLOCK, PACKED_HEADER, Storage,
};
use super::{
    Bounds, Point, Triangle,
    tree::{LANES, cheapest_cut},
};
use anyhow::{Context, Result, ensure};
use std::{
    collections::HashMap,
    fs::File,
    io::{BufWriter, Read, Seek, SeekFrom, Write},
    path::Path,
};

const REGION: usize = PACKED_BLOCK * if cfg!(test) { 2 } else { 512 };
const COLUMN_METERS: f32 = 64.;
const TRIANGLE_BYTES: usize = 36;
const SPOOL_BUFFER: usize = TRIANGLE_BYTES * 1024;

pub(crate) fn pack_fog_of_war(input: &Path, output: &Path) -> Result<()> {
    let (opaque, count) = pack(input, output)?;
    println!(
        "Packed {opaque} opaque triangles from {count} surfaces into {}",
        output.display()
    );
    Ok(())
}

pub(super) fn pack(input: &Path, output: &Path) -> Result<(usize, usize)> {
    ensure!(
        !output.try_exists()?,
        "output already exists: {}",
        output.display()
    );
    let (mut source, blocks) = Storage::open_path(input)?;
    let count = source.surfaces;
    let opaque = blocks
        .iter()
        .map(|block| usize::from(block.triangles))
        .sum::<usize>();
    let directory = output
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let mut temporary = tempfile::Builder::new()
        .prefix("fog-of-war.bin.")
        .suffix(".tmp")
        .tempfile_in(directory)?;
    let mut writer = BufWriter::with_capacity(256 * 1024, temporary.as_file_mut());
    writer.write_all(&[0; PACKED_HEADER])?;
    let mut encoder = Encoder::default();
    if opaque <= REGION {
        let mut triangles = Vec::with_capacity(opaque);
        for block in &blocks {
            source.read(block)?;
            triangles.extend_from_slice(&source.triangles);
        }
        encoder.write_region(&mut writer, &mut triangles)?;
    } else {
        let mut spool = Spool::fill(&mut source, &blocks, tempfile::tempfile_in(directory)?)?;
        for region in 0..spool.ends.len() {
            encoder.write_region(&mut writer, &mut spool.region(region)?)?;
        }
    }
    writer.rewind()?;
    let surfaces = (count as u32).to_le_bytes();
    let solid = (opaque as u32).to_le_bytes();
    encoder.digest.update(&surfaces);
    encoder.digest.update(&solid);
    writer.write_all(PACKED)?;
    writer.write_all(&surfaces)?;
    writer.write_all(&solid)?;
    writer.write_all(&encoder.digest.finalize().to_le_bytes())?;
    writer.flush()?;
    drop(writer);
    temporary.as_file().sync_all()?;
    temporary
        .persist_noclobber(output)
        .with_context(|| format!("writing {}", output.display()))?;
    Ok((opaque, count))
}

#[derive(Default)]
struct Encoder {
    vertices: HashMap<[u32; 3], u16>,
    coordinates: Vec<[u32; 3]>,
    indices: Vec<u16>,
    planes: Vec<u8>,
    compressed: Vec<u8>,
    digest: crc32fast::Hasher,
}

impl Encoder {
    fn write_region(&mut self, writer: &mut impl Write, triangles: &mut [Triangle]) -> Result<()> {
        order_blocks(triangles);
        for block in triangles.chunks(PACKED_BLOCK) {
            self.encode(block);
            self.compressed
                .resize(lz4_flex::block::get_maximum_output_size(MAX_DECODED), 0);
            let bytes = lz4_flex::block::compress_into(&self.planes, &mut self.compressed)?;
            let bounds = Bounds::around(block.as_flattened());
            let mut meta = [0; BLOCK_HEADER];
            for (dst, value) in meta
                .as_chunks_mut::<4>()
                .0
                .iter_mut()
                .zip(bounds.min.into_iter().chain(bounds.max))
            {
                dst.copy_from_slice(&value.to_le_bytes());
            }
            meta[24..].copy_from_slice(&u16::try_from(bytes)?.to_le_bytes());
            let payload = &self.compressed[..bytes];
            self.digest.update(&meta);
            self.digest.update(payload);
            writer.write_all(&meta)?;
            writer.write_all(payload)?;
        }
        Ok(())
    }

    fn encode(&mut self, block: &[Triangle]) {
        self.vertices.clear();
        self.coordinates.clear();
        self.indices.clear();
        for p in block.iter().flatten() {
            let bits = p.map(f32::to_bits);
            let index = self.vertices.entry(bits).or_insert_with(|| {
                self.coordinates.push(bits);
                (self.coordinates.len() - 1) as u16
            });
            self.indices.push(*index);
        }
        self.planes.clear();
        for axis in 0..3 {
            for byte in 0..4 {
                self.planes
                    .extend(self.coordinates.iter().map(|p| p[axis].to_le_bytes()[byte]));
            }
        }
        for byte in 0..2 {
            self.planes
                .extend(self.indices.iter().map(|v| v.to_le_bytes()[byte]));
        }
    }
}

type Column = ([i32; 2], usize);

struct Spool {
    file: File,
    ends: Vec<usize>,
}

fn column(&[corner, ..]: &Triangle) -> [i32; 2] {
    std::array::from_fn(|axis| (corner[axis] / COLUMN_METERS).floor() as i32)
}

fn divide(columns: &mut [Column], regions: &mut Vec<Vec<Column>>) {
    let total: usize = columns.iter().map(|(_, count)| count).sum();
    if total <= REGION || columns.len() == 1 {
        regions.push(columns.to_vec());
        return;
    }
    let extent = |axis: usize| {
        let values = columns.iter().map(|(cell, _)| i64::from(cell[axis]));
        values.clone().max().unwrap_or_default() - values.min().unwrap_or_default()
    };
    let axis = usize::from(extent(1) > extent(0));
    columns.sort_unstable_by_key(|(cell, _)| (cell[axis], cell[1 - axis]));
    let mut below = 0;
    let middle = columns
        .iter()
        .position(|(_, count)| {
            below += count;
            below * 2 >= total
        })
        .unwrap_or_default()
        .clamp(1, columns.len() - 1);
    let (left, right) = columns.split_at_mut(middle);
    divide(left, regions);
    divide(right, regions);
}

impl Spool {
    fn fill(source: &mut Storage, blocks: &[Block], mut file: File) -> Result<Self> {
        let mut columns: HashMap<[i32; 2], usize> = HashMap::new();
        for block in blocks {
            source.read(block)?;
            for triangle in &source.triangles {
                *columns.entry(column(triangle)).or_default() += 1;
            }
        }
        let mut columns: Vec<_> = columns.into_iter().collect();
        columns.sort_unstable();
        let mut regions = Vec::new();
        divide(&mut columns, &mut regions);
        let mut region_of = HashMap::new();
        let mut next = Vec::with_capacity(regions.len());
        let mut end = 0;
        let mut ends = Vec::with_capacity(regions.len());
        for (region, columns) in regions.into_iter().enumerate() {
            next.push(end);
            for (cell, count) in columns {
                region_of.insert(cell, region);
                end += count;
            }
            ends.push(end / PACKED_BLOCK * PACKED_BLOCK);
        }
        if let Some(last) = ends.last_mut() {
            *last = end;
        }
        let mut buffers = vec![Vec::with_capacity(SPOOL_BUFFER); next.len()];
        let mut flush = |buffer: &mut Vec<u8>, end: usize| {
            let start = end * TRIANGLE_BYTES - buffer.len();
            file.seek(SeekFrom::Start(start as u64))?;
            file.write_all(buffer)?;
            buffer.clear();
            anyhow::Ok(())
        };
        for block in blocks {
            source.read(block)?;
            for triangle in &source.triangles {
                let region = region_of[&column(triangle)];
                let buffer = &mut buffers[region];
                for value in triangle.as_flattened() {
                    buffer.extend(value.to_le_bytes());
                }
                next[region] += 1;
                if buffer.len() == SPOOL_BUFFER {
                    flush(buffer, next[region])?;
                }
            }
        }
        for (buffer, end) in buffers.iter_mut().zip(next) {
            flush(buffer, end)?;
        }
        Ok(Self { file, ends })
    }

    fn region(&mut self, region: usize) -> Result<Vec<Triangle>> {
        let start = region.checked_sub(1).map_or(0, |last| self.ends[last]);
        let mut bytes = vec![0; (self.ends[region] - start) * TRIANGLE_BYTES];
        self.file
            .seek(SeekFrom::Start((start * TRIANGLE_BYTES) as u64))?;
        self.file.read_exact(&mut bytes)?;
        let value = |record: &[u8; TRIANGLE_BYTES], at: usize| {
            f32::from_le_bytes(std::array::from_fn(|byte| record[at * 4 + byte]))
        };
        Ok(bytes
            .as_chunks()
            .0
            .iter()
            .map(|record| {
                std::array::from_fn(|corner| {
                    std::array::from_fn(|axis| value(record, corner * 3 + axis))
                })
            })
            .collect())
    }
}

fn order_blocks(triangles: &mut [Triangle]) {
    if triangles.len() <= PACKED_BLOCK {
        order_triangles(triangles);
        return;
    }
    let (axis, below) = cheapest_cut(triangles, |triangle| Bounds::around(triangle))
        .unwrap_or((0, triangles.len() / 2));
    let last = (triangles.len() - 1) / PACKED_BLOCK;
    let middle = (below as f32 / PACKED_BLOCK as f32).round() as usize;
    let middle = middle.clamp(1, last) * PACKED_BLOCK;
    separate(triangles, middle, axis);
    let (left, right) = triangles.split_at_mut(middle);
    order_blocks(left);
    order_blocks(right);
}

struct Entry {
    center: Point,
    index: u32,
}

type Extent = [[f32; 4]; 2];

pub(super) fn order_triangles(triangles: &mut [Triangle]) {
    if triangles.len() <= LANES {
        return;
    }
    let extents: Vec<Extent> = triangles
        .iter()
        .map(|triangle| {
            let Bounds { min, max } = Bounds::around(triangle);
            [min, max].map(|[x, y, z]| [x, y, z, 0.])
        })
        .collect();
    let mut entries: Vec<_> = (0..)
        .zip(triangles.iter())
        .map(|(index, triangle)| Entry {
            center: std::array::from_fn(|axis| center(triangle, axis)),
            index,
        })
        .collect();
    order_entries(&mut entries, &extents);
    let unordered = triangles.to_vec();
    for (triangle, entry) in triangles.iter_mut().zip(entries) {
        *triangle = unordered[entry.index as usize];
    }
}

fn order_entries(entries: &mut [Entry], extents: &[Extent]) {
    let packs = entries.len().div_ceil(LANES);
    if packs < 2 {
        return;
    }
    let middle = packs.next_power_of_two() / 2 * LANES;
    let separate = |entries: &mut [Entry], axis: usize| {
        entries.select_nth_unstable_by(middle, |a, b| a.center[axis].total_cmp(&b.center[axis]));
    };
    let mut best = (f32::INFINITY, 0);
    for axis in 0..3 {
        separate(entries, axis);
        let (left, right) = entries.split_at(middle);
        let found = [left, right]
            .map(|half| half.len() as f32 * bounds_of(half, extents).half_area())
            .iter()
            .sum::<f32>();
        if found < best.0 {
            best = (found, axis);
        }
    }
    if best.1 != 2 {
        separate(entries, best.1);
    }
    let (left, right) = entries.split_at_mut(middle);
    order_entries(left, extents);
    order_entries(right, extents);
}

fn bounds_of(entries: &[Entry], extents: &[Extent]) -> Bounds {
    let mut low = [f32::INFINITY; 4];
    let mut high = [f32::NEG_INFINITY; 4];
    for entry in entries {
        let [min, max] = &extents[entry.index as usize];
        for axis in 0..4 {
            low[axis] = if min[axis] < low[axis] {
                min[axis]
            } else {
                low[axis]
            };
            high[axis] = if max[axis] > high[axis] {
                max[axis]
            } else {
                high[axis]
            };
        }
    }
    let [min, max] = [low, high].map(|[x, y, z, _]| [x, y, z]);
    Bounds { min, max }
}

fn center([a, b, c]: &Triangle, axis: usize) -> f32 {
    a[axis] + b[axis] + c[axis]
}

fn separate(triangles: &mut [Triangle], middle: usize, axis: usize) {
    triangles.select_nth_unstable_by(middle, |a, b| center(a, axis).total_cmp(&center(b, axis)));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn order_whole_triangles(triangles: &mut [Triangle]) {
        let packs = triangles.len().div_ceil(LANES);
        if packs < 2 {
            return;
        }
        let middle = packs.next_power_of_two() / 2 * LANES;
        let costs = [0, 1, 2].map(|axis| {
            separate(triangles, middle, axis);
            let (left, right) = triangles.split_at(middle);
            [left, right]
                .map(|half| half.len() as f32 * Bounds::around(half.as_flattened()).half_area())
                .iter()
                .sum::<f32>()
        });
        let best = (0..3).fold(0, |best, axis| {
            if costs[axis] < costs[best] {
                axis
            } else {
                best
            }
        });
        if best != 2 {
            separate(triangles, middle, best);
        }
        let (left, right) = triangles.split_at_mut(middle);
        order_whole_triangles(left);
        order_whole_triangles(right);
    }

    #[test]
    fn ordering_by_index_gives_the_order_of_moving_whole_triangles() {
        let mut state = 0x1234_5678_u32;
        let mut random = |steps: u32| {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            (state % steps) as f32 - steps as f32 / 2.
        };
        for count in [0, 1, 8, 9, 16, 17, 100, 777, 5000] {
            let mut expected: Vec<Triangle> = (0..count)
                .map(|_| {
                    let [x, y, z] = [random(40), random(20), random(5000) / 100.];
                    [(); 3].map(|()| [x + random(9) / 4., y + random(9) / 4., z + random(9) / 4.])
                })
                .collect();
            let mut found = expected.clone();
            order_whole_triangles(&mut expected);
            order_triangles(&mut found);
            assert!(found == expected, "{count} triangles");
        }
    }
}
