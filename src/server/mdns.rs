use std::{ffi::c_void, io, mem, net::SocketAddr, ptr, sync::LazyLock};

use anyhow::{Context, Result, ensure};
use tokio::sync::oneshot;
use windows_sys::Win32::{
    Foundation::DNS_REQUEST_PENDING,
    NetworkManagement::Dns::{
        DNS_QUERY_REQUEST_VERSION1, DNS_SERVICE_CANCEL, DNS_SERVICE_INSTANCE,
        DNS_SERVICE_REGISTER_REQUEST,
    },
    System::{
        LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW},
        WindowsProgramming::{GetComputerNameW, MAX_COMPUTERNAME_LENGTH},
    },
};

use crate::config::{ServerConfig, StartupState};

pub(super) fn game_port(
    config: &ServerConfig,
    state: &StartupState,
    primary_tcp: Option<SocketAddr>,
) -> Option<u16> {
    let SocketAddr::V4(address) = primary_tcp? else {
        return None;
    };
    (config.local_game
        && config.online
        && !address.ip().is_loopback()
        && address.port() != 0
        && state.convar(b"sv_registerMulticastDns") == Some(b"true"))
    .then_some(address.port())
}

pub(super) fn announce(port: u16) {
    tokio::spawn(async move {
        if let Err(error) = advertise(port).await {
            crate::console::error!("LAN discovery unavailable on port {port} ({error:#})");
        }
    });
}

async fn advertise(port: u16) -> Result<()> {
    let mut host = vec![0; MAX_COMPUTERNAME_LENGTH as usize + 1];
    let mut length = host.len() as u32;
    if unsafe { GetComputerNameW(host.as_mut_ptr(), &mut length) } == 0 {
        return Err(io::Error::last_os_error()).context("GetComputerNameW failed");
    }
    host.truncate(length as usize);
    let api = DNS.as_ref().context("Windows DNS-SD API unavailable")?;
    let status = api.register(host, port, 0)?.await?;
    ensure!(
        status == 0,
        "{}",
        io::Error::from_raw_os_error(status as i32)
    );
    Ok(())
}

type Register =
    unsafe extern "system" fn(*const DNS_SERVICE_REGISTER_REQUEST, *mut DNS_SERVICE_CANCEL) -> u32;
type FreeInstance = unsafe extern "system" fn(*const DNS_SERVICE_INSTANCE);

struct DnsApi {
    register: Register,
    free: FreeInstance,
}

static DNS: LazyLock<Option<DnsApi>> = LazyLock::new(|| unsafe {
    let module = LoadLibraryExW(
        windows_sys::core::w!("dnsapi.dll"),
        ptr::null_mut(),
        LOAD_LIBRARY_SEARCH_SYSTEM32,
    );
    if module.is_null() {
        return None;
    }
    let register = GetProcAddress(module, c"DnsServiceRegister".as_ptr().cast())?;
    let free = GetProcAddress(module, c"DnsServiceFreeInstance".as_ptr().cast())?;
    let register: Register = mem::transmute(register);
    let free: FreeInstance = mem::transmute(free);
    Some(DnsApi { register, free })
});

struct Pending {
    host: Vec<u16>,
    name: Vec<u16>,
    instance: DNS_SERVICE_INSTANCE,
    request: DNS_SERVICE_REGISTER_REQUEST,
    free: FreeInstance,
    done: oneshot::Sender<u32>,
}

impl DnsApi {
    fn register(
        &self,
        mut host: Vec<u16>,
        port: u16,
        interface: u32,
    ) -> io::Result<oneshot::Receiver<u32>> {
        let mut name = host.clone();
        name.extend("._cfx._udp.local\0".encode_utf16());
        host.push(0);
        let (done, receiver) = oneshot::channel();
        let mut pending = Box::new(Pending {
            host,
            name,
            instance: DNS_SERVICE_INSTANCE {
                wPort: port,
                ..Default::default()
            },
            request: DNS_SERVICE_REGISTER_REQUEST {
                Version: DNS_QUERY_REQUEST_VERSION1,
                InterfaceIndex: interface,
                pRegisterCompletionCallback: Some(complete),
                ..Default::default()
            },
            free: self.free,
            done,
        });
        pending.instance.pszInstanceName = pending.name.as_mut_ptr();
        pending.instance.pszHostName = pending.host.as_mut_ptr();
        let pending = Box::into_raw(pending);
        unsafe {
            (*pending).request.pServiceInstance = &raw mut (*pending).instance;
            (*pending).request.pQueryContext = pending.cast();
            let status = (self.register)(&raw const (*pending).request, ptr::null_mut());
            if status != DNS_REQUEST_PENDING as u32 {
                drop(Box::from_raw(pending));
                return Err(io::Error::from_raw_os_error(status as i32));
            }
        }
        Ok(receiver)
    }
}

unsafe extern "system" fn complete(
    status: u32,
    context: *const c_void,
    instance: *const DNS_SERVICE_INSTANCE,
) {
    let pending = unsafe { Box::from_raw(context.cast_mut().cast::<Pending>()) };
    if !instance.is_null() && !ptr::eq(instance, &pending.instance) {
        unsafe { (pending.free)(instance) };
    }
    let _ = pending.done.send(status);
}

#[cfg(test)]
mod tests;
