#[cfg(unix)]
pub(crate) use unix::{Listener, inherited};
#[cfg(windows)]
pub(super) use windows::Listener;

#[cfg(unix)]
mod unix {
    use std::{
        fs::File,
        io::Error,
        os::{
            fd::{AsRawFd, FromRawFd, OwnedFd},
            unix::{net::UnixStream, process::CommandExt},
        },
        process::Command,
    };

    use anyhow::{Context, Result, ensure};

    pub(crate) struct Listener {
        own: UnixStream,
        child: UnixStream,
    }

    impl Listener {
        pub(crate) fn new() -> Result<Self> {
            let (own, child) =
                UnixStream::pair().context("cannot create the Cfx request socket")?;
            Ok(Self { own, child })
        }

        pub(crate) fn pass_to(&self, command: &mut Command) {
            let socket = self.child.as_raw_fd();
            command.arg(socket.to_string());
            unsafe {
                command.pre_exec(move || {
                    if libc::fcntl(socket, libc::F_SETFD, 0) < 0 {
                        return Err(Error::last_os_error());
                    }
                    Ok(())
                });
            }
        }

        pub(crate) fn accept(self, _worker: u32) -> Result<File> {
            Ok(File::from(OwnedFd::from(self.own)))
        }
    }

    pub(crate) fn inherited(name: &str) -> Result<File> {
        let socket: i32 = name.parse().context("invalid Cfx request socket")?;
        ensure!(
            socket > 2 && unsafe { libc::fcntl(socket, libc::F_SETFD, libc::FD_CLOEXEC) } == 0,
            "the Cfx request socket was not passed to this process"
        );
        Ok(unsafe { File::from_raw_fd(socket) })
    }

    #[cfg(test)]
    mod tests {
        use std::{io::Read, process::Stdio};

        use super::*;

        #[test]
        fn only_the_started_child_gets_the_request_socket() {
            let listener = Listener::new().unwrap();
            let socket = listener.child.as_raw_fd();
            let script = |command: &mut Command| {
                command
                    .args(["-c", "eval \"echo ready >&$0\""])
                    .stderr(Stdio::null());
            };
            let mut other = Command::new("bash");
            script(&mut other);
            assert!(!other.arg(socket.to_string()).status().unwrap().success());

            let mut started = Command::new("bash");
            script(&mut started);
            listener.pass_to(&mut started);
            let mut child = started.spawn().unwrap();
            assert!(child.wait().unwrap().success());
            let mut text = String::new();
            let mut requests = listener.accept(child.id()).unwrap();
            requests.read_to_string(&mut text).unwrap();
            assert_eq!(text, "ready\n");
        }

        #[test]
        fn a_missing_request_socket_is_refused() {
            for name in ["", "x", "-1", "0", "2", "1000000"] {
                assert!(inherited(name).is_err(), "{name}");
            }
        }
    }
}

#[cfg(windows)]
mod windows {
    use std::{
        fs::File,
        io::Error,
        os::windows::io::{AsRawHandle, FromRawHandle},
        process::Command,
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

        pub(in crate::escrow) fn pass_to(&self, command: &mut Command) {
            command.arg(&self.name);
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
