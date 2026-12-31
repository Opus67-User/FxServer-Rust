use std::{rc::Rc, sync::Arc};

use anyhow::{Result, ensure};
use curl::easy::List;
use mlua::Lua;
use serde_json::{Value, json};
use tokio::sync::oneshot::{self, error::TryRecvError};

use super::Intercom;
use crate::scripting::natives::players::Players;

const MAX_BODY: usize = 128 * 1024;

fn panel_page(path: &str) -> bool {
    matches!(
        path.split('?').next().unwrap_or_default(),
        "/" | "/server/console"
            | "/server/server-log"
            | "/legacy/serverLog"
            | "/admins"
            | "/legacy/adminManager"
            | "/players"
            | "/history"
            | "/server/resources"
            | "/legacy/resources"
            | "/server/cfg-editor"
            | "/legacy/cfgEditor"
            | "/system/diagnostics"
            | "/system/action-log"
            | "/system/console-log"
            | "/insights/player-drops"
            | "/allowlist"
            | "/legacy/allowlist"
            | "/ban-identifiers"
    )
}

fn panel_path(path: &str) -> String {
    format!("/{}", path.trim_start_matches('/'))
}

fn live_route(method: &str, path: &str) -> bool {
    let Some(query) = path.strip_prefix("/socket.io/?") else {
        return false;
    };
    let mut rooms = 0;
    matches!(method, "GET" | "POST")
        && form_urlencoded::parse(query.as_bytes()).all(|(name, value)| match name.as_ref() {
            "rooms" => {
                rooms += 1;
                matches!(
                    value.as_ref(),
                    "status" | "dashboard" | "serverlog" | "liveconsole"
                )
            }
            "transport" => value == "polling",
            _ => true,
        })
        && rooms == 1
}

fn menu_route(method: &str, path: &str) -> bool {
    if path.len() > 500
        || path
            .bytes()
            .any(|b| !(33..=126).contains(&b) || matches!(b, b'#' | b'\\'))
    {
        return false;
    }
    if live_route(method, path) {
        return true;
    }
    if method == "GET"
        && (panel_page(path)
            || matches!(
                path.split('?')
                    .next()
                    .unwrap_or_default()
                    .trim_end_matches('/'),
                "/serverLog/partial"
                    | "/player/search"
                    | "/player/stats"
                    | "/history/search"
                    | "/history/stats"
                    | "/history/action"
                    | "/diagnostics/getDiagnostics"
                    | "/playerDropsData"
                    | "/systemLog/action"
                    | "/systemLog/console"
                    | "/whitelist/requests"
                    | "/whitelist/approvals"
                    | "/settings/banTemplates"
                    | "/perfChartData/svMain"
                    | "/perfChartData/svNetwork"
                    | "/perfChartData/svSync"
            ))
    {
        return true;
    }
    if matches!(
        path,
        "/cfgEditor/save"
            | "/fxserver/controls"
            | "/fxserver/commands"
            | "/fxserver/schedule"
            | "/history/revokeAction"
            | "/whitelist/requests/approve"
            | "/whitelist/requests/deny"
            | "/whitelist/requests/deny_all"
            | "/whitelist/approvals/add"
            | "/whitelist/approvals/remove"
    ) {
        return method == "POST";
    }
    let Some((route, id)) = path.split_once("?mutex=current&netid=") else {
        return false;
    };
    id.parse::<u16>()
        .is_ok_and(|n| n != 0 && n.to_string() == id)
        && matches!(
            (method, route),
            ("GET", "/player")
                | (
                    "POST",
                    "/player/message"
                        | "/player/warn"
                        | "/player/kick"
                        | "/player/ban"
                        | "/player/save_note"
                        | "/player/whitelist"
                )
        )
}

fn signed_identifiers(ids: &[String]) -> Option<String> {
    let license = ids.first()?.strip_prefix("license:")?;
    if license.len() != 40
        || !license.bytes().all(|b| b.is_ascii_hexdigit())
        || ids
            .iter()
            .any(|id| id.contains(',') || id.chars().any(char::is_control))
    {
        return None;
    }
    Some(ids.join(","))
}

impl Intercom {
    pub(in crate::scripting) fn bind_menu(
        &self,
        lua: &Lua,
        players: &Rc<Players>,
    ) -> mlua::Result<()> {
        let connection = self.clone();
        let roster = Rc::downgrade(players);
        let begin = lua.create_function(
            move |lua, (id, method, path, body): (u16, String, String, String)| {
                let Some(ids) = roster.upgrade().and_then(|p| p.session_identifiers(id)) else {
                    return Ok(None);
                };
                let Some(identifiers) = signed_identifiers(&ids) else {
                    return Ok(None);
                };
                let path = panel_path(&path);
                let auth = method == "GET" && path == "/auth/self";
                if (!auth && !menu_route(&method, &path)) || body.len() > MAX_BODY {
                    return Ok(None);
                }
                let Ok(runtime) = tokio::runtime::Handle::try_current() else {
                    return Ok(None);
                };
                let html = panel_page(&path);
                let live = live_route(&method, &path);
                let client = connection.clone();
                let (send, mut receive) = oneshot::channel();
                runtime.spawn_blocking(move || {
                    let payload = (method == "POST").then_some(body.as_bytes());
                    let result = if html {
                        client.panel_request(&identifiers, &path)
                    } else if live {
                        client.live_request(&identifiers, &path, payload)
                    } else {
                        client
                            .menu_request(&identifiers, &path, payload)
                            .map(|(status, data)| (status, data.to_string()))
                    };
                    let _ = send.send(result);
                });
                let roster = roster.clone();
                lua.create_function_mut(move |_, ()| {
                    if !roster
                        .upgrade()
                        .and_then(|p| p.session_identifiers(id))
                        .is_some_and(|current| Arc::ptr_eq(&current, &ids))
                    {
                        return Ok((Some(410), String::new(), false));
                    }
                    match receive.try_recv() {
                        Ok(Ok((status, body))) => Ok((Some(status), body, html)),
                        Err(TryRecvError::Empty) => Ok((None, String::new(), false)),
                        _ => Ok((
                            Some(502),
                            r#"{"error":"txAdmin unavailable"}"#.to_owned(),
                            false,
                        )),
                    }
                })
                .map(Some)
            },
        )?;
        lua.globals().raw_set("__txAdminMenuRequest", begin)
    }

    fn live_request(
        &self,
        identifiers: &str,
        path: &str,
        payload: Option<&[u8]>,
    ) -> Result<(u32, String)> {
        let (status, data) = self.request_bytes(path, self.menu_headers(identifiers)?, payload)?;
        Ok((status, String::from_utf8(data)?))
    }

    fn panel_request(&self, identifiers: &str, path: &str) -> Result<(u32, String)> {
        let (status, data) = self.request_bytes(path, self.menu_headers(identifiers)?, None)?;
        let html = String::from_utf8(data)?
            .replace("nui://monitor/panel/", "https://monitor/WebPipe/")
            .replace("nui://monitor/web/public/", "https://monitor/WebPipe/");
        Ok((status, html))
    }

    fn menu_headers(&self, identifiers: &str) -> Result<List> {
        let mut headers = List::new();
        headers.append(&format!("X-TxAdmin-Token: {}", self.0.token))?;
        headers.append(&format!("X-TxAdmin-Identifiers: {identifiers}"))?;
        Ok(headers)
    }

    fn menu_request(
        &self,
        identifiers: &str,
        path: &str,
        payload: Option<&[u8]>,
    ) -> Result<(u32, Value)> {
        let (status, data) = self.request(path, self.menu_headers(identifiers)?, payload)?;
        if path != "/auth/self" {
            return Ok((status, data));
        }
        if status != 200
            || data.get("error").is_some()
            || !matches!(data.get("logout"), None | Some(Value::Bool(false)))
        {
            return Ok((403, json!({"logout":true})));
        }
        let name = data["name"].as_str().unwrap_or_default();
        ensure!(!name.trim().is_empty(), "missing txAdmin account");
        let permissions: Vec<String> = serde_json::from_value(data["permissions"].clone())?;
        Ok((200, json!({"name":name, "permissions":permissions})))
    }
}

#[cfg(test)]
mod tests {
    use std::{
        ffi::OsString,
        io::{BufRead, BufReader, Write},
        net::TcpListener,
    };

    use super::*;

    #[test]
    fn rejects_lan_only_identities_and_non_menu_routes() {
        assert!(signed_identifiers(&["ip:127.0.0.1".into()]).is_none());
        let license = format!("license:{}", "a".repeat(40));
        assert!(signed_identifiers(&[license.clone(), "fivem:1,discord:2".into()]).is_none());
        assert!(signed_identifiers(&[license.clone(), "discord:1\r\n".into()]).is_none());
        assert_eq!(
            signed_identifiers(&[license.clone(), "fivem:42".into()]),
            Some(format!("{license},fivem:42"))
        );
        assert!(menu_route("GET", "/player?mutex=current&netid=12"));
        assert!(menu_route("POST", "/player/warn?mutex=current&netid=1"));
        for path in [
            "/cfgEditor/save",
            "/fxserver/controls",
            "/fxserver/commands",
            "/fxserver/schedule",
            "/history/revokeAction",
            "//whitelist/requests/approve",
            "//whitelist/requests/deny",
            "//whitelist/requests/deny_all",
            "//whitelist/approvals/add",
            "//whitelist/approvals/remove",
        ] {
            let path = &panel_path(path);
            assert!(menu_route("POST", path));
            assert!(!menu_route("GET", path));
        }
        assert!(!menu_route("POST", "/whitelist/approvals/clear"));
        for path in [
            "/server/console",
            "/admins?name=Example",
            "/legacy/adminManager?name=Example",
            "/systemLog/action",
            "/systemLog/console",
            "/perfChartData/svMain/",
            "/server/cfg-editor",
            "/legacy/cfgEditor?refresh12345678",
            "/server/server-log?refresh12345678",
            "/legacy/serverLog",
            "/serverLog/partial?dir=older&ref=1234567890123",
            "//whitelist/requests?",
            "//whitelist/approvals",
        ] {
            let path = &panel_path(path);
            assert!(menu_route("GET", path));
            assert!(!menu_route("POST", path));
        }
        for room in ["status", "dashboard", "serverlog", "liveconsole"] {
            let path = format!("/socket.io/?rooms={room}&EIO=4&transport=polling&t=x&sid=y");
            assert!(menu_route("GET", &path) && menu_route("POST", &path));
            assert!(!menu_route("DELETE", &path));
        }
        for query in [
            "",
            "EIO=4&transport=polling",
            "rooms=playerlist&transport=polling",
            "rooms=status%2Cliveconsole&transport=polling",
            "rooms=status&rooms=liveconsole&transport=polling",
            "rooms=status&transport=websocket",
        ] {
            assert!(!menu_route("GET", &format!("/socket.io/?{query}")));
        }
        assert!(!menu_route("GET", "/server/server-log/../intercom/monitor"));
        assert!(!menu_route("GET", "/server/server-log?refresh\r\nX-Test:1"));
        for path in [
            "/auth/self",
            "/intercom/monitor",
            "/player?mutex=current&netid=-1",
            "/player?mutex=current&netid=1&admin=1",
            "/player/kick?mutex=current&netid=1",
        ] {
            assert!(!menu_route("GET", path));
        }
    }

    fn test_client(listener: &TcpListener) -> Result<Intercom> {
        let host = listener.local_addr()?.to_string();
        let client = Intercom::from_args(
            &[
                "+set",
                "txAdminServerMode",
                "true",
                "+set",
                "txAdmin-luaComHost",
                &host,
                "+set",
                "txAdmin-luaComToken",
                "fixture-only",
            ]
            .map(OsString::from),
        )
        .unwrap();
        Ok(client)
    }

    fn fetch_panel(path: &'static str, body: &'static str) -> Result<String> {
        let listener = TcpListener::bind("127.0.0.1:0")?;
        let client = test_client(&listener)?;
        let server = std::thread::spawn(move || {
            let (mut socket, _) = listener.accept().unwrap();
            let lines: Vec<_> = BufReader::new(&socket)
                .lines()
                .map_while(Result::ok)
                .take_while(|line| !line.is_empty())
                .collect();
            assert_eq!(lines[0], format!("GET {path} HTTP/1.1"));
            assert!(
                lines
                    .iter()
                    .any(|line| line == "X-TxAdmin-Identifiers: fivem:42")
            );
            write!(socket,"HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",body.len()).unwrap();
        });
        let (status, html) = client.panel_request("fivem:42", path)?;
        server.join().unwrap();
        assert_eq!(status, 200);
        assert!(html.contains(r#"<base href="https://monitor/WebPipe/">"#));
        Ok(html)
    }

    #[test]
    fn panel_loads_the_dashboard_module_and_stylesheet_through_webpipe() -> Result<()> {
        let html = fetch_panel(
            "/server/server-log?refresh12345678",
            r#"<base href="https://monitor/WebPipe/">
            <script type="module" crossorigin src="nui://monitor/panel/index-lfmle4vp.v800.js"></script>
            <link rel="stylesheet" crossorigin href="nui://monitor/panel/index-l7rafwnv.v800.css">"#,
        )?;
        for file in ["index-lfmle4vp.v800.js", "index-l7rafwnv.v800.css"] {
            assert!(
                include_str!("../../../tools/portable/panel-files.txt")
                    .lines()
                    .any(|entry| entry == format!("panel/{file}"))
            );
            assert!(html.contains(&format!("https://monitor/WebPipe/{file}")));
        }
        Ok(())
    }

    #[test]
    fn panel_serves_legacy_assets_through_webpipe() -> Result<()> {
        let html = fetch_panel(
            "/legacy/serverLog?refresh12345678",
            r#"<base href="https://monitor/WebPipe/"><script src="nui://monitor/web/public/js/txadmin/base.js?txVer=8.1.3"></script>"#,
        )?;
        assert!(html.contains("https://monitor/WebPipe/js/txadmin/base.js?txVer=8.1.3"));
        Ok(())
    }

    #[test]
    fn saving_a_large_cfg_reaches_txadmin_whole_and_waits_for_a_slow_answer() -> Result<()> {
        use std::{io::Read, time::Duration};

        let listener = TcpListener::bind("127.0.0.1:0")?;
        let client = test_client(&listener)?;
        let body = json!({"cfgData": "ensure example\n".repeat(5000)}).to_string();
        assert!(body.len() > 64 * 1024 && body.len() < MAX_BODY);
        let sent = body.clone();
        let server = std::thread::spawn(move || {
            let (socket, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(socket);
            let mut head = String::new();
            while !head.ends_with("\r\n\r\n") {
                reader.read_line(&mut head).unwrap();
            }
            assert!(head.starts_with("POST /cfgEditor/save HTTP/1.1\r\n"));
            let mut received = vec![0; sent.len()];
            reader.read_exact(&mut received).unwrap();
            assert_eq!(received, sent.as_bytes());
            std::thread::sleep(Duration::from_millis(2500));
            let reply = r#"{"type":"success"}"#;
            write!(
                reader.get_mut(),
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{reply}",
                reply.len()
            )
            .unwrap();
        });
        let reply = client.menu_request("fivem:42", "/cfgEditor/save", Some(body.as_bytes()))?;
        assert_eq!(reply, (200, json!({"type":"success"})));
        server.join().unwrap();
        Ok(())
    }

    #[test]
    fn live_updates_forward_the_raw_poll_and_payload() -> Result<()> {
        use std::io::Read;

        const PATH: &str = "/socket.io/?rooms=status&transport=polling&sid=1";
        let listener = TcpListener::bind("127.0.0.1:0")?;
        let client = test_client(&listener)?;
        let server = std::thread::spawn(move || {
            for (method, sent, reply) in [("GET", "", "42[\"status\",{}]"), ("POST", "40", "ok")] {
                let (socket, _) = listener.accept().unwrap();
                let mut reader = BufReader::new(socket);
                let mut head = String::new();
                while !head.ends_with("\r\n\r\n") {
                    reader.read_line(&mut head).unwrap();
                }
                assert!(head.starts_with(&format!("{method} {PATH} HTTP/1.1\r\n")));
                assert!(head.contains("X-TxAdmin-Token: fixture-only\r\n"));
                assert!(head.contains("X-TxAdmin-Identifiers: fivem:42\r\n"));
                let mut body = vec![0; sent.len()];
                reader.read_exact(&mut body).unwrap();
                assert_eq!(body, sent.as_bytes());
                write!(
                    reader.get_mut(),
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{reply}",
                    reply.len()
                )
                .unwrap();
            }
        });
        assert_eq!(
            client.live_request("fivem:42", PATH, None)?,
            (200, "42[\"status\",{}]".into())
        );
        assert_eq!(
            client.live_request("fivem:42", PATH, Some(b"40"))?,
            (200, "ok".into())
        );
        server.join().unwrap();
        Ok(())
    }

    #[test]
    fn a_full_console_history_fits_in_one_reply() -> Result<()> {
        const PATH: &str = "/socket.io/?rooms=liveconsole&transport=polling&sid=1";
        let listener = TcpListener::bind("127.0.0.1:0")?;
        let client = test_client(&listener)?;
        let history = "\\u001b".repeat(256 * 1024);
        let reply = history.clone();
        let server = std::thread::spawn(move || {
            let (mut socket, _) = listener.accept().unwrap();
            BufReader::new(&socket)
                .lines()
                .map_while(Result::ok)
                .take_while(|line| !line.is_empty())
                .for_each(drop);
            write!(
                socket,
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{reply}",
                reply.len()
            )
            .unwrap();
        });
        assert_eq!(client.live_request("fivem:42", PATH, None)?, (200, history));
        server.join().unwrap();
        Ok(())
    }

    #[test]
    fn authentication_forwards_only_the_account_and_permissions() -> Result<()> {
        let listener = TcpListener::bind("127.0.0.1:0")?;
        let client = test_client(&listener)?;
        let server = std::thread::spawn(move || {
            for body in [
                r#"{"name":"fixture","permissions":["players.heal"],"csrfToken":"private"}"#,
                r#"{"name":"fixture","logout":true,"permissions":["all_permissions"]}"#,
                r#"{"name":"fixture","permissions":"all_permissions"}"#,
            ] {
                let (mut socket, _) = listener.accept().unwrap();
                let lines: Vec<_> = BufReader::new(&socket)
                    .lines()
                    .map_while(Result::ok)
                    .take_while(|line| !line.is_empty())
                    .collect();
                assert_eq!(lines[0], "GET /auth/self HTTP/1.1");
                assert!(
                    lines
                        .iter()
                        .any(|line| line == "X-TxAdmin-Token: fixture-only")
                );
                assert!(
                    lines
                        .iter()
                        .any(|line| line == "X-TxAdmin-Identifiers: fivem:42")
                );
                write!(socket,"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",body.len()).unwrap();
            }
        });
        let check = || client.menu_request("fivem:42", "/auth/self", None);
        assert_eq!(
            check()?,
            (
                200,
                json!({"name":"fixture","permissions":["players.heal"]})
            )
        );
        assert_eq!(check()?.0, 403);
        assert!(check().is_err());
        server.join().unwrap();
        Ok(())
    }

    #[test]
    fn menu_preserves_pending_replies_only_for_current_admins() -> mlua::Result<()> {
        check_menu_replies(false)?;
        check_menu_replies(true)
    }

    fn check_menu_replies(reassembly: bool) -> mlua::Result<()> {
        let lua = Lua::new();
        lua.globals().set("reassembly", reassembly)?;
        lua.load(r#"
            TX_SERVER_MODE, TX_MENU_ENABLED, source = true, true, 7
            function GetConvarBool(name, fallback)
                assert(name == 'sv_enableNetEventReassembly' and fallback == true)
                return reassembly
            end
            panel = '<html>' .. string.rep('x', 196608) .. '</html>'
            handlers, calls, ticks = {}, {}, {}
            function RegisterNetEvent(name, fn) handlers[name] = fn end
            AddEventHandler = RegisterNetEvent
            function DoesPlayerExist(id) return id == 7 or id == 8 end
            function GetGameTimer() return 100 end
            function GetPlayers() return {'7', '8'} end
            function GetPlayerName() return 'tester' end
            function SetTimeout(_, fn) table.insert(ticks, fn) end
            replies = {}
            local function record(name, ...)
                calls[name] = {...}
                if name == 'txcl:webpipe:resp' then table.insert(replies, {...}) end
            end
            function TriggerClientEvent(name, ...)
                if name == 'txcl:webpipe:resp' then
                    assert(not reassembly or select(3, ...) == 403)
                end
                record(name, ...)
            end
            function TriggerLatentClientEvent(name, target, rate, ...)
                assert(reassembly and name == 'txcl:webpipe:resp' and rate == 500000)
                assert(TX_ADMINS[tostring(target)])
                record(name, target, ...)
            end
            function TriggerEvent() end
            function __txAdminMenuRequest(id, method, path)
                assert(DoesPlayerExist(id) and method == 'GET')
                if path == '/player?mutex=current&netid=7' then
                    return function() return 200, 'player' end
                end
                if path == '/server/server-log?refresh12345678' then
                    return function() return 200, panel, true end
                end
                if path == '/socket.io/?rooms=status&transport=polling' then
                    return function() return 200, 'live' end
                end
                assert(path == '/auth/self')
                return function() return authStatus or 200, 'fixture' end
            end
            json = {decode = function() return {name = 'fixture', permissions = {'players.heal'}} end}
        "#).exec()?;
        lua.load(include_str!("../../../tools/portable/monitor/menu.lua"))
            .exec()?;
        lua.load(
            r#"
            local function step(index)
                table.remove(ticks, index or 1)()
            end
            local check = handlers['txsv:checkIfAdmin']
            local drop = handlers.playerDropped
            check()
            drop()
            step()
            assert(not TX_ADMINS['7'] and not calls['txcl:setAdmin'])
            check()
            step()
            assert(calls['txcl:setAdmin'][2] == 'fixture')
            assert(TX_ADMINS['7'].perms[1] == 'players.heal')
            local function lookup(n)
                handlers['txsv:webpipe:req'](n, 'GET', '/player?mutex=current&netid=7', {}, '')
            end
            local reply = 'txcl:webpipe:resp'
            handlers['txsv:webpipe:req'](10, 'GET', '/server/server-log?refresh12345678', {}, '')
            step()
            assert(#replies == 1 and calls[reply][1] == 7 and calls[reply][2] == 10)
            assert(calls[reply][3] == 200 and calls[reply][4] == panel)
            assert(calls[reply][5]['Content-Type'] == 'text/html; charset=utf-8')
            assert(calls[reply][5]['Content-Security-Policy']:find('cfx%-nui%-monitor'))
            calls[reply], replies = nil, {}
            lookup(1)
            check()
            step()
            assert(not calls[reply])
            step()
            step()
            assert(calls[reply][2] == 1 and calls[reply][3] == 200 and calls[reply][4] == 'player')
            lookup(2)
            check()
            step(2)
            step()
            assert(calls[reply][2] == 2 and calls[reply][3] == 200)
            lookup(3)
            handlers['txAdmin:events:adminsUpdated']()
            assert(calls[reply][2] == 3 and calls[reply][3] == 403)
            local closed = #replies
            step()
            assert(#replies == closed)
            table.remove(replies)
            assert(not TX_ADMINS['7'] and calls['txcl:reAuth'])
            handlers['txsv:webpipe:req'](1, 'GET', '/player', {}, '')
            assert(calls['txcl:webpipe:resp'][3] == 403)
            check()
            step()
            lookup(4)
            drop()
            step()
            assert(calls[reply][3] == 403)
            assert(not TX_ADMINS['7'])
            check()
            step()
            for n = 5, 9 do lookup(n) end
            assert(calls[reply][2] == 9 and calls[reply][3] == 429)
            local function live(n)
                handlers['txsv:webpipe:req'](n, 'GET', '/socket.io/?rooms=status&transport=polling', {}, '')
            end
            live(20)
            step(#ticks)
            assert(calls[reply][2] == 20 and calls[reply][3] == 200 and calls[reply][4] == 'live')
            table.remove(replies)
            authStatus = 403
            check()
            step(5)
            assert(not TX_ADMINS['7'])
            for n = 5, 8 do
                step()
                assert(replies[n][2] == n and replies[n][3] == 403 and replies[n][4] == '{}')
            end
            assert(#replies == 8 and #ticks == 0)
            drop()
            authStatus, replies = nil, {}
            check()
            source = 8
            check()
            step()
            step()
            assert(TX_ADMINS['7'] and TX_ADMINS['8'])
            lookup(1)
            source = 7
            lookup(1)
            drop()
            check()
            step(3)
            step()
            step()
            assert(TX_ADMINS['7'] and TX_ADMINS['8'])
            assert(#replies == 1 and replies[1][1] == 8 and replies[1][2] == 1)
            assert(replies[1][3] == 200 and #ticks == 0)
        "#,
        )
        .exec()
    }
}
