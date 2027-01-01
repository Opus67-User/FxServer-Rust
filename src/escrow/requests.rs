#[cfg(windows)]
pub(super) use windows::Listener;

#[cfg(not(windows))]
pub(super) struct Listener {
    socket: std::os::unix::net::UnixListener,
    path: std::path::PathBuf,
    _directory: tempfile::TempDir,
}

#[cfg(not(windows))]
impl Listener {
    pub(super) fn new() -> anyhow::Result<Self> {
        let directory = tempfile::Builder::new()
            .prefix(super::RESOURCE_PREFIX)
            .tempdir()?;
        let path = directory.path().join("requests");
        Ok(Self {
            socket: std::os::unix::net::UnixListener::bind(&path)?,
            path,
            _directory: directory,
        })
    }

    pub(super) fn name(&self) -> &std::path::Path {
        &self.path
    }

    pub(super) fn accept(self, _worker: u32) -> anyhow::Result<std::fs::File> {
        let (stream, _) = self.socket.accept()?;
        Ok(std::os::fd::OwnedFd::from(stream).into())
    }
}

#[cfg(windows)]
mod windows {
    use std::{
        fs::File,
        io::Error,
        os::windows::io::{AsRawHandle, FromRawHandle},
        ptr,
    };

    use anyhow::{Context, Result, ensure};
    use windows_sys::Win32::{
        Foundation::{ERROR_PIPE_CONNECTED, INVALID_HANDLE_VALUE},
        Storage::FileSystem::{FILE_FLAG_FIRST_PIPE_INSTANCE, PIPE_ACCESS_DUPLEX},
        System::Pipes::{
            ConnectNamedPipe, CreateNamedPipeW, GetNamedPipeClientProcessId, PIPE_READMODE_BYTE,
            PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_WAIT,
        },
    };

    const BUFFER: u32 = 64 * 1024;

    pub(in crate::escrow) struct Listener {
        pipe: File,
        name: String,
    }

    impl Listener {
        pub(in crate::escrow) fn new() -> Result<Self> {
            let mut id = [0; 16];
            getrandom::fill(&mut id).context("cannot name the Cfx request pipe")?;
            let name = format!(r"\\.\pipe\fxserver-rust-{:032x}", u128::from_ne_bytes(id));
            let wide: Vec<_> = name.encode_utf16().chain([0]).collect();
            let handle = unsafe {
                CreateNamedPipeW(
                    wide.as_ptr(),
                    PIPE_ACCESS_DUPLEX | FILE_FLAG_FIRST_PIPE_INSTANCE,
                    PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
                    1,
                    BUFFER,
                    BUFFER,
                    0,
                    ptr::null(),
                )
            };
            ensure!(
                handle != INVALID_HANDLE_VALUE,
                "cannot create the Cfx request pipe: {}",
                Error::last_os_error()
            );
            let pipe = unsafe { File::from_raw_handle(handle) };
            Ok(Self { pipe, name })
        }

        pub(in crate::escrow) fn name(&self) -> &str {
            &self.name
        }

        pub(in crate::escrow) fn accept(self, worker: u32) -> Result<File> {
            let handle = self.pipe.as_raw_handle();
            if unsafe { ConnectNamedPipe(handle, ptr::null_mut()) } == 0 {
                let error = Error::last_os_error();
                ensure!(
                    error.raw_os_error() == Some(ERROR_PIPE_CONNECTED as i32),
                    "the Cfx resource host did not open its request pipe: {error}"
                );
            }
            let mut client = 0;
            let known = unsafe { GetNamedPipeClientProcessId(handle, &mut client) } != 0;
            ensure!(
                known && client == worker,
                "another program opened the Cfx request pipe"
            );
            Ok(self.pipe)
        }
    }
}
