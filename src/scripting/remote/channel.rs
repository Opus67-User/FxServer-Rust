#[cfg(windows)]
pub(in crate::scripting) use windows::{Channel, Ended};

#[cfg(not(windows))]
pub(in crate::scripting) use other::Channel;

#[cfg(not(windows))]
mod other {
    use std::io::{Read, Result, Write};

    pub(in crate::scripting) enum Channel {}

    impl Channel {
        pub(in crate::scripting) fn open(_process: u32) -> Result<(Self, [u64; 3])> {
            Err(std::io::ErrorKind::Unsupported.into())
        }

        pub(in crate::scripting) fn spin(&mut self, _busy: bool) {
            match *self {}
        }

        pub(in crate::scripting) fn claim(&self) -> bool {
            match *self {}
        }
    }

    impl Read for Channel {
        fn read(&mut self, _target: &mut [u8]) -> Result<usize> {
            match *self {}
        }
    }

    impl Write for Channel {
        fn write(&mut self, _source: &[u8]) -> Result<usize> {
            match *self {}
        }

        fn flush(&mut self) -> Result<()> {
            match *self {}
        }
    }
}

#[cfg(windows)]
mod windows {
    use std::{
        ffi::c_void,
        hint::spin_loop,
        io::{Error, ErrorKind, Read, Result, Write},
        os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
        ptr::{self, NonNull},
        sync::{
            OnceLock,
            atomic::{AtomicU32, AtomicU64, Ordering},
        },
        thread::{available_parallelism, yield_now},
        time::{Duration, Instant},
    };

    use windows_sys::Win32::{
        Foundation::{
            DUPLICATE_SAME_ACCESS, DuplicateHandle, HANDLE, INVALID_HANDLE_VALUE, WAIT_OBJECT_0,
        },
        System::Threading::{
            CreateEventW, GetCurrentProcess, INFINITE, OpenProcess, PROCESS_DUP_HANDLE,
            PROCESS_SYNCHRONIZE, SetEvent, WaitForMultipleObjects, WaitForSingleObject,
        },
    };

    const SPIN: Duration = Duration::from_micros(50);
    const YIELD: Duration = Duration::from_millis(2);
    const CHECKS: u32 = 32;
    const ASLEEP: u32 = 1;
    const LISTENING: u32 = 2;
    const CAPACITY: usize = 64 * 1024;
    const PAGE_READWRITE: u32 = 4;
    const FILE_MAP_WRITE: u32 = 2;

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn CreateFileMappingW(
            file: HANDLE,
            security: *const c_void,
            protection: u32,
            size_high: u32,
            size_low: u32,
            name: *const u16,
        ) -> HANDLE;
        fn MapViewOfFile(
            mapping: HANDLE,
            access: u32,
            offset_high: u32,
            offset_low: u32,
            size: usize,
        ) -> *mut c_void;
        fn UnmapViewOfFile(address: *const c_void) -> i32;
    }

    #[repr(C, align(64))]
    struct Line<T>(T);

    #[repr(C)]
    struct Ring {
        written: Line<AtomicU64>,
        read: Line<AtomicU64>,
        waiting: Line<AtomicU32>,
        data: [u8; CAPACITY],
    }

    struct View(NonNull<Ring>);

    impl View {
        fn new(section: HANDLE) -> Result<Self> {
            let size = size_of::<[Ring; 2]>();
            let address = unsafe { MapViewOfFile(section, FILE_MAP_WRITE, 0, 0, size) };
            NonNull::new(address.cast())
                .map(Self)
                .ok_or_else(Error::last_os_error)
        }
    }

    impl Drop for View {
        fn drop(&mut self) {
            unsafe { UnmapViewOfFile(self.0.as_ptr().cast()) };
        }
    }

    struct Cursor {
        ring: NonNull<Ring>,
        position: u64,
    }

    impl Cursor {
        fn written(&self) -> &AtomicU64 {
            unsafe { &(*self.ring.as_ptr()).written.0 }
        }

        fn read(&self) -> &AtomicU64 {
            unsafe { &(*self.ring.as_ptr()).read.0 }
        }

        fn waiting(&self) -> &AtomicU32 {
            unsafe { &(*self.ring.as_ptr()).waiting.0 }
        }

        fn span(&self, size: usize) -> (*mut u8, usize) {
            let offset = self.position as usize % CAPACITY;
            let data = unsafe {
                (&raw mut (*self.ring.as_ptr()).data)
                    .cast::<u8>()
                    .add(offset)
            };
            (data, size.min(CAPACITY - offset))
        }
    }

    pub(in crate::scripting) struct Channel {
        spins: bool,
        incoming: Cursor,
        outgoing: Cursor,
        wake: OwnedHandle,
        wake_peer: OwnedHandle,
        process: OwnedHandle,
        _view: View,
    }

    fn owned(handle: HANDLE) -> Result<OwnedHandle> {
        if handle.is_null() {
            return Err(Error::last_os_error());
        }
        Ok(unsafe { OwnedHandle::from_raw_handle(handle) })
    }

    fn event() -> Result<OwnedHandle> {
        owned(unsafe { CreateEventW(ptr::null(), 0, 0, ptr::null()) })
    }

    pub(in crate::scripting) struct Ended(OwnedHandle);

    impl Ended {
        pub(in crate::scripting) fn new() -> Result<Self> {
            owned(unsafe { CreateEventW(ptr::null(), 1, 0, ptr::null()) }).map(Self)
        }

        pub(in crate::scripting) fn set(&self) {
            unsafe { SetEvent(self.0.as_raw_handle()) };
        }

        pub(in crate::scripting) fn is_set(&self) -> bool {
            unsafe { WaitForSingleObject(self.0.as_raw_handle(), 0) == WAIT_OBJECT_0 }
        }
    }

    fn checked(size: u64) -> Result<usize> {
        match usize::try_from(size) {
            Ok(size) if size <= CAPACITY => Ok(size),
            _ => Err(Error::new(ErrorKind::InvalidData, "damaged shared memory")),
        }
    }

    fn several_processors() -> bool {
        static SEVERAL: OnceLock<bool> = OnceLock::new();
        *SEVERAL.get_or_init(|| available_parallelism().is_ok_and(|count| count.get() > 1))
    }

    impl Channel {
        pub(in crate::scripting) fn open_until(
            process: u32,
            ended: &Ended,
        ) -> Result<(Self, [u64; 3])> {
            let (mut channel, handles) = Self::open(process)?;
            channel.process = ended.0.try_clone()?;
            Ok((channel, handles))
        }

        pub(in crate::scripting) fn close(&self) {
            self.outgoing.written().store(u64::MAX, Ordering::SeqCst);
            self.incoming.read().store(u64::MAX, Ordering::SeqCst);
            unsafe { SetEvent(self.wake_peer.as_raw_handle()) };
        }

        pub(in crate::scripting) fn open(process: u32) -> Result<(Self, [u64; 3])> {
            let access = PROCESS_DUP_HANDLE | PROCESS_SYNCHRONIZE;
            let process = owned(unsafe { OpenProcess(access, 0, process) })?;
            let section = owned(unsafe {
                CreateFileMappingW(
                    INVALID_HANDLE_VALUE,
                    ptr::null(),
                    PAGE_READWRITE,
                    0,
                    size_of::<[Ring; 2]>() as u32,
                    ptr::null(),
                )
            })?;
            let view = View::new(section.as_raw_handle())?;
            let (wake, wake_peer) = (event()?, event()?);
            let mut handles = [0; 3];
            for (source, target) in [&section, &wake_peer, &wake].into_iter().zip(&mut handles) {
                let mut handle = ptr::null_mut();
                let copied = unsafe {
                    DuplicateHandle(
                        GetCurrentProcess(),
                        source.as_raw_handle(),
                        process.as_raw_handle(),
                        &mut handle,
                        0,
                        0,
                        DUPLICATE_SAME_ACCESS,
                    )
                };
                if copied == 0 {
                    return Err(Error::last_os_error());
                }
                *target = handle as u64;
            }
            let cursor = |ring| Cursor { ring, position: 0 };
            let channel = Self {
                spins: true,
                outgoing: cursor(view.0),
                incoming: cursor(unsafe { view.0.add(1) }),
                wake,
                wake_peer,
                process,
                _view: view,
            };
            Ok((channel, handles))
        }

        pub(in crate::scripting) fn spin(&mut self, busy: bool) {
            self.spins = busy;
        }

        pub(in crate::scripting) fn claim(&self) -> bool {
            let waiting = self.outgoing.waiting();
            waiting
                .compare_exchange(LISTENING, 0, Ordering::SeqCst, Ordering::SeqCst)
                .is_ok()
        }

        fn received(&self, order: Ordering) -> Result<usize> {
            let written = self.incoming.written().load(order);
            checked(written.wrapping_sub(self.incoming.position))
        }

        fn wait(&self) -> Result<usize> {
            let mut size = self.received(Ordering::Acquire)?;
            if size == 0 && self.spins && several_processors() {
                let limit = Instant::now() + SPIN;
                while size == 0 && Instant::now() < limit {
                    for _ in 0..CHECKS {
                        size = self.received(Ordering::Acquire)?;
                        if size != 0 {
                            break;
                        }
                        spin_loop();
                    }
                }
            }
            while size == 0 {
                self.incoming.waiting().store(ASLEEP, Ordering::SeqCst);
                size = self.received(Ordering::SeqCst)?;
                if size == 0 {
                    let handles = [self.wake.as_raw_handle(), self.process.as_raw_handle()];
                    let signal =
                        unsafe { WaitForMultipleObjects(2, handles.as_ptr(), 0, INFINITE) };
                    size = self.received(Ordering::SeqCst)?;
                    if signal != WAIT_OBJECT_0 {
                        return Ok(size);
                    }
                }
            }
            self.incoming.waiting().store(0, Ordering::Relaxed);
            Ok(size)
        }

        fn space(&self) -> Result<usize> {
            let start = Instant::now();
            loop {
                let read = self.outgoing.read().load(Ordering::Acquire);
                let used = checked(self.outgoing.position.wrapping_sub(read))?;
                if used < CAPACITY {
                    return Ok(CAPACITY - used);
                }
                if start.elapsed() < YIELD {
                    yield_now();
                } else if unsafe { WaitForSingleObject(self.process.as_raw_handle(), 1) }
                    == WAIT_OBJECT_0
                {
                    return Err(ErrorKind::BrokenPipe.into());
                }
            }
        }
    }

    impl Read for Channel {
        fn read(&mut self, target: &mut [u8]) -> Result<usize> {
            if target.is_empty() {
                return Ok(0);
            }
            let size = self.wait()?.min(target.len());
            let (data, size) = self.incoming.span(size);
            unsafe { ptr::copy_nonoverlapping(data, target.as_mut_ptr(), size) };
            self.incoming.position += size as u64;
            let position = self.incoming.position;
            self.incoming.read().store(position, Ordering::Release);
            Ok(size)
        }
    }

    impl Write for Channel {
        fn write(&mut self, source: &[u8]) -> Result<usize> {
            if source.is_empty() {
                return Ok(0);
            }
            let size = self.space()?.min(source.len());
            let (data, size) = self.outgoing.span(size);
            unsafe { ptr::copy_nonoverlapping(source.as_ptr(), data, size) };
            self.outgoing.position += size as u64;
            let position = self.outgoing.position;
            self.outgoing.written().store(position, Ordering::SeqCst);
            let waiting = self.outgoing.waiting();
            if waiting.load(Ordering::SeqCst) == ASLEEP
                && waiting
                    .compare_exchange(ASLEEP, 0, Ordering::SeqCst, Ordering::SeqCst)
                    .is_ok()
                && unsafe { SetEvent(self.wake_peer.as_raw_handle()) } == 0
            {
                return Err(Error::last_os_error());
            }
            Ok(size)
        }

        fn flush(&mut self) -> Result<()> {
            Ok(())
        }
    }

    #[cfg(test)]
    mod tests {
        use std::process::{Command, Stdio};

        use super::*;
        use crate::escrow::{read_packet, write_packet};

        fn pair() -> (Channel, Channel) {
            let (server, handles) = Channel::open(std::process::id()).unwrap();
            let [section, wake, wake_peer] =
                handles.map(|handle| owned(handle as usize as HANDLE).unwrap());
            let view = View::new(section.as_raw_handle()).unwrap();
            let process = unsafe { OpenProcess(PROCESS_SYNCHRONIZE, 0, std::process::id()) };
            let cursor = |ring| Cursor { ring, position: 0 };
            let host = Channel {
                spins: false,
                incoming: cursor(view.0),
                outgoing: cursor(unsafe { view.0.add(1) }),
                wake,
                wake_peer,
                process: owned(process).unwrap(),
                _view: view,
            };
            (server, host)
        }

        struct Sent(Channel);

        unsafe impl Send for Sent {}

        #[test]
        fn channel_returns_messages_of_every_size_in_order() {
            let (mut server, host) = pair();
            let host = Sent(host);
            let echo = std::thread::spawn(move || {
                let Sent(mut host) = { host };
                while let Ok(message) = read_packet(&mut host, usize::MAX) {
                    if message.is_empty() {
                        return;
                    }
                    write_packet(&mut host, &message).unwrap();
                }
            });
            for round in 0..200_usize {
                server.spin(round % 2 == 0);
                let size = [1, 7, 4096, CAPACITY - 4, CAPACITY, CAPACITY * 5 + 3][round % 6];
                let message: Vec<u8> = (0..size).map(|index| (index ^ round) as u8).collect();
                write_packet(&mut server, &message).unwrap();
                assert!(read_packet(&mut server, usize::MAX).unwrap() == message);
            }
            write_packet(&mut server, b"").unwrap();
            echo.join().unwrap();
        }

        #[test]
        fn only_a_listening_peer_is_claimed_and_only_once() {
            let (server, host) = pair();
            assert!(!server.claim());
            host.incoming.waiting().store(ASLEEP, Ordering::SeqCst);
            assert!(!server.claim());
            host.incoming.waiting().store(LISTENING, Ordering::SeqCst);
            assert!(server.claim());
            assert!(!server.claim());
        }

        #[test]
        fn a_late_wake_up_check_does_not_end_listening() {
            let (mut server, host) = pair();
            host.incoming.waiting().store(LISTENING, Ordering::SeqCst);
            server.write_all(b"late").unwrap();
            assert!(server.claim());
        }

        #[test]
        fn damaged_positions_are_refused() {
            let (mut server, _host) = pair();
            let ahead = CAPACITY as u64 + 1;
            server.incoming.written().store(ahead, Ordering::SeqCst);
            assert!(server.read(&mut [0; 4]).is_err());
            server.outgoing.read().store(ahead, Ordering::SeqCst);
            assert!(server.write(&[0; 4]).is_err());
        }

        #[test]
        fn a_stopped_process_ends_the_channel_after_its_last_message() {
            let mut child = Command::new("cmd.exe")
                .args(["/d", "/c", "set /p wait="])
                .stdin(Stdio::piped())
                .stdout(Stdio::null())
                .spawn()
                .unwrap();
            let (mut server, _) = Channel::open(child.id()).unwrap();
            let last = unsafe { &mut (*server.incoming.ring.as_ptr()).data };
            last[..2].copy_from_slice(b"ok");
            server.incoming.written().store(2, Ordering::SeqCst);
            child.kill().unwrap();
            child.wait().unwrap();
            let mut text = String::new();
            server.read_to_string(&mut text).unwrap();
            assert_eq!(text, "ok");
            let error = server.write_all(&[0; CAPACITY + 1]).unwrap_err();
            assert_eq!(error.kind(), ErrorKind::BrokenPipe);
        }
    }
}
