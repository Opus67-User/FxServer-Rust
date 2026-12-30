use std::fs::File;

use anyhow::Result;
use sha2::{Digest, Sha256};

#[cfg(any(
    test,
    all(target_os = "windows", target_arch = "x86_64", target_env = "msvc")
))]
mod catalog;
mod escrow;
mod hashing;
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
pub(super) mod linux;
#[cfg(all(target_os = "windows", target_arch = "x86_64", target_env = "msvc"))]
pub(super) mod windows;

fn fingerprint(inputs: &mut [(String, File, [u8; 32])]) -> Result<String> {
    let workers = std::thread::available_parallelism()
        .map_or(1, usize::from)
        .min(4);
    hashing::hash_files(inputs, workers)?;
    let mut hash = Sha256::new();
    for (name, _, digest) in inputs {
        hash.update(name.as_bytes());
        hash.update([0]);
        hash.update(digest);
    }
    Ok(hash.finalize().iter().map(|b| format!("{b:02x}")).collect())
}
