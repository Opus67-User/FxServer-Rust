use super::*;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use windows_sys::Win32::{
    Foundation::FILETIME,
    NetworkManagement::IpHelper::{GetUdpStatistics, MIB_UDPSTATS},
    System::{
        ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS},
        Threading::{
            GetProcessHandleCount, GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
            PROCESS_VM_READ,
        },
    },
};

fn process(pid: u32) -> Result<OwnedHandle> {
    let raw = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_VM_READ, 0, pid) };
    if raw.is_null() {
        return Err(std::io::Error::last_os_error().into());
    }
    Ok(unsafe { OwnedHandle::from_raw_handle(raw) })
}

pub(super) fn handles(pid: u32) -> Result<usize> {
    let process = process(pid)?;
    let mut count = 0;
    if unsafe { GetProcessHandleCount(process.as_raw_handle(), &mut count) } == 0 {
        return Err(std::io::Error::last_os_error().into());
    }
    Ok(count as usize)
}

pub(super) fn usage(pid: u32) -> (u64, u64) {
    let process = process(pid).expect("query process statistics");
    let handle = process.as_raw_handle();
    let [mut created, mut exited, mut kernel, mut user] = [FILETIME::default(); 4];
    let mut memory = PROCESS_MEMORY_COUNTERS::default();
    let size = size_of::<PROCESS_MEMORY_COUNTERS>() as u32;
    unsafe {
        assert_ne!(
            GetProcessTimes(handle, &mut created, &mut exited, &mut kernel, &mut user),
            0
        );
        assert_ne!(K32GetProcessMemoryInfo(handle, &mut memory, size), 0);
    }
    let ticks = |time: FILETIME| ((time.dwHighDateTime as u64) << 32) | time.dwLowDateTime as u64;
    (
        (ticks(kernel) + ticks(user)) / 100_000,
        (memory.WorkingSetSize / 1048576) as u64,
    )
}

pub(super) fn udp_errors() -> Result<u32> {
    let mut counters = MIB_UDPSTATS::default();
    let code = unsafe { GetUdpStatistics(&mut counters) };
    if code != 0 {
        return Err(std::io::Error::from_raw_os_error(code as i32).into());
    }
    Ok(counters.dwInErrors)
}
