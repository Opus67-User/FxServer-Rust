use super::*;
use std::cell::Cell;

#[test]
fn windows_request_preserves_the_service_until_completion() -> Result<()> {
    thread_local! {
        static REQUEST: Cell<*const DNS_SERVICE_REGISTER_REQUEST> = const { Cell::new(ptr::null()) };
    }

    unsafe extern "system" fn defer(
        request: *const DNS_SERVICE_REGISTER_REQUEST,
        _: *mut DNS_SERVICE_CANCEL,
    ) -> u32 {
        REQUEST.set(request);
        DNS_REQUEST_PENDING as u32
    }

    unsafe extern "system" fn free(_: *const DNS_SERVICE_INSTANCE) {}

    let api = DnsApi {
        register: defer,
        free,
    };
    let mut result = api.register("PC01".encode_utf16().collect(), 32178, 0)?;
    let request = unsafe { REQUEST.take().as_ref() }.context("missing DNS-SD request")?;
    let pending = unsafe { request.pQueryContext.cast::<Pending>().as_ref() }
        .context("missing registration context")?;
    assert_eq!(request.Version, DNS_QUERY_REQUEST_VERSION1);
    assert_eq!(request.InterfaceIndex, 0);
    assert_eq!(request.unicastEnabled, 0);
    assert!(ptr::eq(request.pServiceInstance, &pending.instance));
    let instance = &pending.instance;
    assert_eq!(instance.wPort, 32178);
    assert_eq!(instance.dwPropertyCount, 0);
    assert!(instance.ip4Address.is_null() && instance.ip6Address.is_null());
    assert!(ptr::eq(instance.pszHostName, pending.host.as_ptr()));
    assert!(ptr::eq(instance.pszInstanceName, pending.name.as_ptr()));
    assert_eq!(String::from_utf16(&pending.host)?, "PC01\0");
    assert_eq!(String::from_utf16(&pending.name)?, "PC01._cfx._udp.local\0");
    let callback = request.pRegisterCompletionCallback.unwrap();
    unsafe { callback(5, request.pQueryContext, ptr::null()) };
    assert_eq!(result.try_recv()?, 5);
    Ok(())
}

#[test]
fn only_online_ipv4_game_listeners_can_advertise() {
    let mut config = ServerConfig::default();
    config.local_game = true;
    config.online = true;
    let state = StartupState::new(&config);
    let mut state = StartupState::write(&state);
    let primary = Some("0.0.0.0:32178".parse().unwrap());
    assert_eq!(game_port(&config, &state, primary), Some(32178));
    assert_eq!(game_port(&config, &state, None), None);
    for address in ["0.0.0.0:0", "127.0.0.2:30120", "[::1]:30120", "[::]:30120"] {
        assert_eq!(
            game_port(&config, &state, Some(address.parse().unwrap())),
            None
        );
    }
    config.online = false;
    assert_eq!(game_port(&config, &state, primary), None);
    config.online = true;
    config.local_game = false;
    assert_eq!(game_port(&config, &state, primary), None);
    config.local_game = true;
    state.set_convar(b"sv_registerMulticastDns", b"0");
    assert_eq!(game_port(&config, &state, primary), None);
}

#[tokio::test]
#[ignore = "registers a temporary DNS-SD service with Windows"]
async fn windows_registers_game_service_on_loopback() -> Result<()> {
    let listener = std::net::TcpListener::bind("127.0.0.1:0")?;
    let port = listener.local_addr()?.port();
    let host = format!("FxTest{}", std::process::id());
    let result = DNS
        .as_ref()
        .context("Windows DNS-SD API unavailable")?
        .register(host.encode_utf16().collect(), port, 1)?;
    let status = tokio::time::timeout(std::time::Duration::from_secs(10), result).await??;
    assert_eq!(status, 0, "{}", io::Error::from_raw_os_error(status as i32));
    Ok(())
}

#[tokio::test]
async fn dns_after_bind() -> Result<()> {
    use crate::server::endpoints::Bound;
    use std::net::{TcpListener, UdpSocket};

    let mut config = ServerConfig::default();
    config.local_game = true;
    config.online = true;
    let state = StartupState::new(&config);
    let calls = Cell::new(None);
    let ready = |config: &ServerConfig, address| {
        if let Some(port) = game_port(config, &StartupState::read(&state), Some(address)) {
            assert_eq!(calls.replace(Some(port)), None);
        }
    };
    let busy = TcpListener::bind("127.0.0.1:0")?;
    let first = busy.local_addr()?;
    config.tcp_endpoints = vec![first];
    config.udp_endpoints = vec!["127.0.0.1:0".parse()?];
    let bind = async |settings: &ServerConfig| -> Result<_> {
        let sockets = Bound::bind(settings).await?;
        let primary = sockets.tcp[0].local_addr()?;
        ready(settings, primary);
        Ok((sockets, primary))
    };
    assert!(bind(&config).await.is_err());
    let udp = UdpSocket::bind("127.0.0.1:0")?;
    config.tcp_endpoints = vec!["127.0.0.1:0".parse()?];
    config.udp_endpoints = vec![udp.local_addr()?];
    assert!(bind(&config).await.is_err());
    config.udp_endpoints = vec!["127.0.0.1:0".parse()?];
    config.tcp_endpoints = vec![first, "[::1]:0".parse()?, "127.0.0.1:0".parse()?];
    let (sockets, primary) = bind(&config).await?;
    assert_eq!(sockets.tcp.len(), 2);
    assert!(primary.is_ipv6());
    let v4 = sockets.tcp[1].local_addr()?;
    assert!(v4.is_ipv4());
    ready(&config, v4);
    ready(&config, SocketAddr::from(([0u16; 8], primary.port())));
    assert_eq!(calls.get(), None);
    ready(&config, SocketAddr::from(([192, 0, 2, 1], v4.port())));
    assert_eq!(calls.get(), Some(v4.port()));
    Ok(())
}
