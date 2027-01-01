use std::{
    fs::{File, OpenOptions},
    io,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};

static CHANGES: AtomicU64 = AtomicU64::new(0);

pub(crate) fn changed() {
    CHANGES.fetch_add(1, Ordering::Relaxed);
}

pub(crate) fn changes() -> u64 {
    CHANGES.load(Ordering::Relaxed)
}

pub(crate) fn open(root: &Path, path: &Path) -> io::Result<Option<File>> {
    #[cfg(windows)]
    let (file, resolved) = {
        let file = File::open(path)?;
        let resolved = final_path(&file)?;
        (file, resolved)
    };
    #[cfg(not(windows))]
    let (file, resolved) = {
        let resolved = path.canonicalize()?;
        if !resolved.starts_with(root) || !resolved.metadata()?.is_file() {
            return Ok(None);
        }
        (File::open(&resolved)?, resolved)
    };
    let contained = resolved.starts_with(root) && file.metadata()?.is_file();
    Ok(contained.then_some(file))
}

pub(crate) fn open_resolved(options: &OpenOptions, path: &Path) -> io::Result<(File, PathBuf)> {
    #[cfg(windows)]
    {
        let file = options.open(path)?;
        let resolved = final_path(&file)?;
        Ok((file, resolved))
    }
    #[cfg(not(windows))]
    {
        let resolved = path.canonicalize()?;
        if !resolved.metadata()?.is_file() {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        Ok((options.open(&resolved)?, resolved))
    }
}

#[cfg(windows)]
fn final_path(file: &File) -> io::Result<PathBuf> {
    use std::os::windows::{ffi::OsStringExt, io::AsRawHandle};
    use windows_sys::Win32::Storage::FileSystem::GetFinalPathNameByHandleW;

    let mut buffer = vec![0_u16; 512];
    loop {
        let capacity = u32::try_from(buffer.len()).map_err(io::Error::other)?;
        let length = unsafe {
            GetFinalPathNameByHandleW(file.as_raw_handle(), buffer.as_mut_ptr(), capacity, 0)
        } as usize;
        if length == 0 {
            return Err(io::Error::last_os_error());
        }
        if length < buffer.len() {
            buffer.truncate(length);
            return Ok(std::ffi::OsString::from_wide(&buffer).into());
        }
        buffer.resize(length + 1, 0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_regular_files_below_the_root_are_opened() -> io::Result<()> {
        let directory = tempfile::tempdir()?;
        let base = directory.path().canonicalize()?;
        let root = base.join("resource");
        let deep = root.join("a".repeat(120)).join("b".repeat(120));
        std::fs::create_dir_all(&deep)?;
        for path in [
            root.join("in.lua"),
            deep.join("deep.lua"),
            base.join("out.lua"),
        ] {
            std::fs::write(path, "x")?;
        }
        assert!(open(&root, &root.join("in.lua"))?.is_some());
        assert!(open(&root, &deep.join("deep.lua"))?.is_some());
        assert!(open(&root, &base.join("out.lua"))?.is_none());
        assert!(!matches!(open(&root, &deep), Ok(Some(_))));
        let missing = open(&root, &root.join("missing.lua")).unwrap_err();
        assert_eq!(missing.kind(), io::ErrorKind::NotFound);
        let link = root.join("link.lua");
        #[cfg(windows)]
        let linked = std::os::windows::fs::symlink_file(base.join("out.lua"), &link);
        #[cfg(unix)]
        let linked = std::os::unix::fs::symlink(base.join("out.lua"), &link);
        if linked.is_ok() {
            assert!(open(&root, &link)?.is_none());
        }
        #[cfg(windows)]
        {
            let junction = root.join("junction");
            let created = std::process::Command::new("cmd")
                .args(["/C", "mklink", "/J"])
                .args([&junction, &base])
                .output()?;
            if created.status.success() {
                assert!(open(&root, &junction.join("out.lua"))?.is_none());
                std::fs::remove_dir(&junction)?;
            }
        }
        Ok(())
    }
}
