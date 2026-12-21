use super::storage::{self, BLOCK_HEADER, MAX_DECODED, PACKED, PACKED_BLOCK, PACKED_HEADER, RAW};
use super::{Bounds, Triangle, tree::LEAF_SIZE};
use anyhow::{Context, Result, ensure};
use std::{
    collections::HashMap,
    io::{BufReader, BufWriter, Seek, Write},
    path::Path,
};

const SORT_BATCH: usize = PACKED_BLOCK * 512;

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
    let file = storage::open_file(input).with_context(|| format!("opening {}", input.display()))?;
    let mut reader = BufReader::with_capacity(256 * 1024, file);
    let (magic, count) = storage::header(&mut reader)?;
    ensure!(&magic == RAW, "expected an FXLOS001 export");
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
    let mut batch = Vec::with_capacity(SORT_BATCH);
    let mut encoder = Encoder::default();
    let opaque = storage::raw_blocks(&mut reader, count, |_, triangles| {
        for &triangle in triangles {
            batch.push(triangle);
            if batch.len() == SORT_BATCH {
                encoder.write_batch(&mut writer, &mut batch)?;
                batch.clear();
            }
        }
        Ok(())
    })?;
    encoder.write_batch(&mut writer, &mut batch)?;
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
    fn write_batch(&mut self, writer: &mut impl Write, triangles: &mut [Triangle]) -> Result<()> {
        order_triangles(triangles);
        for block in triangles.chunks(PACKED_BLOCK) {
            self.encode(block);
            self.compressed
                .resize(lz4_flex::block::get_maximum_output_size(MAX_DECODED), 0);
            let bytes = lz4_flex::block::compress_into(&self.planes, &mut self.compressed)?;
            let bounds = Bounds::around(block);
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

fn order_triangles(triangles: &mut [Triangle]) {
    if triangles.len() <= LEAF_SIZE {
        return;
    }
    let axis = Bounds::around(triangles).longest_axis();
    let center = |[a, b, c]: &Triangle| a[axis] + b[axis] + c[axis];
    let middle = triangles.len() / 2;
    triangles.select_nth_unstable_by(middle, |a, b| center(a).total_cmp(&center(b)));
    let (left, right) = triangles.split_at_mut(middle);
    order_triangles(left);
    order_triangles(right);
}
