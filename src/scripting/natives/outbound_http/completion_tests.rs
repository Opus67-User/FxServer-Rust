use super::*;
use crate::config::{ServerConfig, StartupState};
use std::time::Instant;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpListener;

#[tokio::test]
async fn completes_once_when_response_exceeds_lua_memory() -> anyhow::Result<()> {
    check_completion(512 * 1024, 64 * 1024).await
}

#[tokio::test]
async fn completes_once_when_response_exceeds_event_limit() -> anyhow::Result<()> {
    check_completion(messagepack::MAX_BYTES, 4 * 1024 * 1024).await
}

async fn check_completion(size: usize, available: usize) -> anyhow::Result<()> {
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let lua = crate::scripting::new_vm()?;
    let globals = lua.globals();
    globals.raw_set("Citizen", lua.create_table()?)?;
    globals.raw_set("url", format!("http://{}/", listener.local_addr()?))?;
    scheduler::register(&lua)?;
    let events = Rc::new(Events::new(None));
    super::super::events::register(
        &lua,
        &globals,
        "probe",
        &events,
        None,
        StartupState::new(&ServerConfig::default()),
    )?;
    let requests = Rc::new(Requests::default());
    let (sender, mut replies) = mpsc::unbounded_channel();
    register(&lua, &globals, "probe", &requests, &sender)?;
    lua.load(
        r#"
        callbacks, resumed = 0, 0
        pending = setmetatable({}, {__mode = 'k'})
        local request = PerformHttpRequest
        function PerformHttpRequest(url, finish, ...)
            pending[finish] = true
            return request(url, finish, ...)
        end
        PerformHttpRequest(url, function(...)
            callbacks = callbacks + 1
            result = table.pack(...)
        end)
        CreateThread(function()
            awaited = table.pack(PerformHttpRequestAwait(url))
            resumed = resumed + 1
        end)
        "#,
    )
    .exec()?;
    scheduler::tick(&lua, "probe", Instant::now());
    assert_eq!(requests.active.borrow().len(), 2);
    lua.gc_collect()?;
    let limit = lua.set_memory_limit(lua.used_memory() + available)?;
    tokio::time::timeout(Duration::from_secs(5), async {
        for _ in 0..2 {
            let (stream, _) = listener.accept().await?;
            let mut reader = BufReader::new(stream);
            let mut head = String::new();
            while !head.ends_with("\r\n\r\n") {
                assert_ne!(reader.read_line(&mut head).await?, 0);
            }
            let mut stream = reader.into_inner();
            let response =
                format!("HTTP/1.1 200 OK\r\nContent-Length: {size}\r\nConnection: close\r\n\r\n");
            stream.write_all(response.as_bytes()).await?;
            stream.write_all(&vec![b'x'; size]).await?;
            let reply = replies.recv().await.unwrap();
            assert_eq!(reply.response.body.as_ref().unwrap().len(), size);
            requests.complete(reply, &events)?;
        }
        Ok::<_, anyhow::Error>(())
    })
    .await??;
    assert!(requests.active.borrow().is_empty());
    scheduler::tick(&lua, "probe", Instant::now());
    lua.set_memory_limit(limit)?;
    lua.gc_collect()?;
    lua.load(
        r#"
        assert(next(pending) == nil)
        for token = 0, 1 do
            TriggerEvent('__cfx_internal:httpResponse', token, 200, 'duplicate', {})
        end
        assert(callbacks == 1 and resumed == 1)
        local function check(values)
            assert(values.n == 4 and values[1] == 0 and values[2] == nil)
            assert(type(values[3]) == 'table' and next(values[3]) == nil)
            assert(values[4] == 'Failure handling HTTP response')
        end
        check(result)
        check(awaited)
        "#,
    )
    .exec()?;
    Ok(())
}
