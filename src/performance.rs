use std::{hint::black_box, time::Instant};

pub(crate) fn report(name: &str, mut samples: Vec<u64>, checksum: u64) {
    samples.sort_unstable();
    println!(
        "P2 {name} {} {} {checksum}",
        samples[samples.len() / 2],
        samples[(samples.len() * 95).div_ceil(100) - 1]
    );
}

pub(crate) fn measure(name: &str, count: usize, mut run: impl FnMut(usize) -> u64) {
    let mut samples = Vec::new();
    let mut checksum = 0u64;
    for step in 0..count + 3 {
        let start = Instant::now();
        checksum = checksum.wrapping_add(black_box(run(step)));
        if step >= 3 {
            samples.push(start.elapsed().as_nanos() as u64);
        }
    }
    report(name, samples, checksum);
}
