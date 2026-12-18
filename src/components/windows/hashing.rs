use std::{cmp::Reverse, fs::File, io::Read};

use anyhow::{Context, Result};
use sha2::{Digest, Sha256};

type Input = (String, File, [u8; 32]);

fn hash_batch<'a>(inputs: impl IntoIterator<Item = &'a mut Input>) -> Result<()> {
    let mut buffer = [0; 65536];
    for (name, file, result) in inputs {
        let mut digest = Sha256::new();
        loop {
            let count = file
                .read(&mut buffer)
                .with_context(|| format!("cannot hash {name}"))?;
            if count == 0 {
                break;
            }
            digest.update(&buffer[..count]);
        }
        *result = digest.finalize().into();
    }
    Ok(())
}

pub(super) fn hash_files(inputs: &mut [Input], workers: usize) -> Result<()> {
    let workers = workers.min(inputs.len());
    if workers <= 1 {
        return hash_batch(inputs);
    }
    let mut order = Vec::with_capacity(inputs.len());
    for input in inputs {
        let size = input
            .1
            .metadata()
            .with_context(|| format!("cannot inspect {}", input.0))?
            .len();
        order.push((size, input));
    }
    order.sort_unstable_by_key(|(size, _)| Reverse(*size));
    let mut groups: Vec<_> = (0..workers).map(|_| (0u64, Vec::new())).collect();
    for (size, input) in order {
        let (load, batch) = groups.iter_mut().min_by_key(|(load, _)| *load).unwrap();
        *load = load.saturating_add(size);
        batch.push(input);
    }
    std::thread::scope(|scope| {
        let jobs = groups
            .into_iter()
            .filter(|(_, group)| !group.is_empty())
            .map(|(_, group)| scope.spawn(move || hash_batch(group)))
            .collect::<Vec<_>>();
        for job in jobs {
            job.join()
                .map_err(|_| anyhow::anyhow!("component verification worker stopped"))??;
        }
        Ok(())
    })
}
