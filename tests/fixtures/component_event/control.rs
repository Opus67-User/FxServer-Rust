use std::{
    env, io,
    os::windows::ffi::OsStrExt,
    sync::atomic::{AtomicUsize, Ordering},
};

#[link(name = "kernel32")]
unsafe extern "system" {
    fn LoadLibraryExW(name: *const u16, file: usize, flags: u32) -> usize;
    fn SetDefaultDllDirectories(flags: u32) -> i32;
}

unsafe extern "C" {
    fn test_native_event(
        module: usize,
        observer: extern "C" fn(),
        count: extern "C" fn() -> usize,
    ) -> bool;
}

static RECEIVED: AtomicUsize = AtomicUsize::new(0);

extern "C" fn receive() {
    RECEIVED.fetch_add(1, Ordering::Relaxed);
}

extern "C" fn count() -> usize {
    RECEIVED.load(Ordering::Relaxed)
}

fn load(name: &str) -> io::Result<usize> {
    let path = env::current_exe()?.with_file_name(name);
    let wide: Vec<_> = path.as_os_str().encode_wide().chain([0]).collect();
    let module = unsafe { LoadLibraryExW(wide.as_ptr(), 0, 0x900) };
    if module == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(module)
}

fn main() -> io::Result<()> {
    assert_ne!(unsafe { SetDefaultDllDirectories(0xa00) }, 0);
    load("CoreRT.dll")?;
    let module = load("citizen-server-instance.dll")?;
    assert!(unsafe { test_native_event(module, receive, count) });
    assert_eq!(count(), 2);
    println!(
        "Native OnServerCreate passed early stop, partial delivery, full delivery and disconnect"
    );
    Ok(())
}
