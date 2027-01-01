# Performance page

A page in the browser that shows live which resource uses how much CPU, memory and network, and which event costs the most.

Type `rustperf page` in the server console and open the link it prints. `rustperf page off` turns the page off and makes the link invalid. To turn it on at every start, add this to `server.cfg`:

```cfg
set sv_performancePage true
```

Nothing is measured while the page is off.

## The link is secret

The part after `#` is a random key. It is new each time the page is turned on, also after a restart. Everyone with the link sees the data, nobody without it does.

The console prints the link with `127.0.0.1`. From another computer, put the server address there.

> The page uses plain HTTP, so others can read the key on the way. Over the internet, use an SSH tunnel or a [proxy](guide.md#nginx-and-other-proxies) with HTTPS.

With a tunnel, the printed link works on your own computer:

```sh
ssh -L 30120:127.0.0.1:30120 user@server
```

## Resources

| Column | Meaning |
| --- | --- |
| CPU | Processor time during the last second. 100% is one full core. All Lua work counts: threads, events, exports, commands and HTTP handlers. When one resource calls another, each gets only its own part. |
| Longest run | The longest time one call kept the server busy since the page was turned on, including waiting for files or for Node.js. |
| Memory | The Lua memory. |
| Data and events, in and out | Events between clients and the server, during the last second. An event that several resources handle counts for each of them. An event to all players counts its size once per player. |

**JavaScript** resources share one process, which is listed once with all of them. A resource with [a process of its own](guide.md#nodejs-verification) shows its CPU and memory as `own process`.

All **C#** resources share one process, and so do protected scripts. That process has its own row, because its use cannot be split between the resources.

## Events

The most expensive event is on top. All numbers are totals since the page was turned on, except the ones per second.

- The time of an event includes the exports it calls. An event that it triggers has its own row. An export also shows up as an event named `__cfx_export_...` when a script looks it up.
- Only the time until the first `Wait` counts for the event. The rest counts for the resource.
- Events from clients count only when a resource listens to them.
- The first 1,000 names get their own row, the rest share `All other events`. Names are cut after 128 bytes.

## Not measured

- Network traffic other than events: state bags, entity updates, downloads, voice and HTTP
- Packet overhead and repeated packets
- Child processes that a JavaScript resource starts
- Work before the page was turned on, such as resource starts at server start
