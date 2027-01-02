import assert from "node:assert/strict"
import { readFileSync } from "node:fs"
import { DatabaseSync } from "node:sqlite"
import test from "node:test"

import worker from "../tools/website-ping/worker.js"

const folder = new URL("../tools/website-ping/", import.meta.url)

function setup() {
  const database = new DatabaseSync(":memory:")
  database.exec(readFileSync(new URL("schema.sql", folder), "utf8"))
  const env = {
    LIMIT: { limit: async ({ key }) => ({ success: key !== "192.0.2.66" }) },
    DB: {
      prepare: (sql) => ({
        bind: (code, time) => ({
          run: async () => database.prepare(sql).run({ 1: code, 2: time }),
        }),
        all: async () => ({ results: database.prepare(sql).all() }),
      }),
    },
  }
  const send = async (body, { path = "/admin/ping", method = "POST", ip = "192.0.2.1", length } = {}) => {
    const headers = { "cf-connecting-ip": ip }
    if (body !== undefined) headers["content-length"] = String(length ?? Buffer.byteLength(body))
    const request = new Request(`https://rust.fxserver.hu${path}`, { method, headers, body })
    return (await worker.fetch(request, env)).status
  }
  const list = (token, method = "GET") =>
    worker.fetch(
      new Request("https://rust.fxserver.hu/admin/servers", {
        method,
        headers: token ? { authorization: `Bearer ${token}` } : {},
      }),
      env,
    )
  const rows = () => database.prepare("SELECT * FROM servers ORDER BY code").all()
  return { send, list, rows }
}

test("a repeated ping updates the same server", async () => {
  const { send, rows } = setup()
  assert.equal(await send('{"code":"abc123"}'), 204)
  assert.equal(await send('{"code":"abc123"}'), 204)
  assert.equal(await send('{"code":"xyz789"}'), 204)
  assert.deepEqual(rows().map(({ code, pings }) => [code, pings]), [["abc123", 2], ["xyz789", 1]])
  for (const row of rows()) assert.ok(row.first_seen <= row.last_seen && row.first_seen > 1.7e9)
})

test("anything else is refused and not stored", async () => {
  const { send, rows } = setup()
  const code = '{"code":"abc123"}'
  for (const body of ["", "null", "{}", "no json", '{"code":["abc123"]}', '{"code":"a b"}', '{"code":"a\'--"}', '{"code":"abcdefghijklm"}'])
    assert.equal(await send(body), 400, body)
  assert.equal(await send(JSON.stringify({ code: "a".repeat(300) })), 413)
  assert.equal(await send(undefined), 413)
  assert.equal(await send(code, { path: "/admin" }), 404)
  assert.equal(await send(undefined, { method: "GET" }), 405)
  assert.equal(await send(code, { ip: "192.0.2.66" }), 429)
  assert.deepEqual(rows(), [])
})

test("only an admin who logged in on the website gets the list", async (context) => {
  const website = "1588664074303049809"
  const admin = "1430646636539019424"
  const logins = {
    admin: [200, { application: { id: website }, user: { id: admin } }],
    visitor: [200, { application: { id: website }, user: { id: "1" } }],
    "other-website": [200, { application: { id: "1" }, user: { id: admin } }],
    "no-identity": [200, { application: { id: website } }],
    expired: [401, {}],
    limited: [429, {}],
  }
  const listed = {
    abc123: {
      hostname: "Host",
      clients: 3,
      sv_maxclients: 64,
      vars: {
        sv_projectName: "^5My ^0Server",
        sv_projectDesc: "Text",
        icon_url: "https://cfx-server-metadata.cfx-services.net/images/1",
        discord_link: "discord.gg/abc",
        Shop: "https://shop.example.com",
        Bad: "javascript:alert(1)",
        banner_connecting: "https://example.com/1.gif",
        tags: "a,b",
      },
    },
    def456: { hostname: "^1Host", clients: 0, sv_maxclients: 8, vars: { icon_url: "https://example.com/1.png" } },
  }
  const cfx = "https://frontend.cfx-services.net/api/servers/single/"
  context.mock.method(globalThis, "fetch", async (url, { headers }) => {
    if (url.startsWith(cfx)) {
      const Data = listed[url.slice(cfx.length)]
      return Data ? Response.json({ Data }) : Response.json({ error: "404" }, { status: 404 })
    }
    assert.equal(url, "https://discord.com/api/v10/oauth2/@me")
    const [status, body] = logins[headers.Authorization.slice("Bearer ".length)]
    return Response.json(body, { status })
  })
  const { send, list } = setup()
  for (const code of ["abc123", "def456", "gone99"]) await send(JSON.stringify({ code }))
  const allowed = await list("admin")
  assert.equal(allowed.status, 200)
  assert.equal(allowed.headers.get("cache-control"), "no-store")
  const servers = Object.fromEntries((await allowed.json()).map(({ code, details }) => [code, details]))
  assert.deepEqual(servers, {
    abc123: { name: "My Server", text: "Text", icon: listed.abc123.vars.icon_url, banner: null, players: 3, slots: 64,
      facts: [["Host name", "Host"], ["Tags", "a, b"], ["OneSync", "Off"]],
      links: [["Discord", "https://discord.gg/abc"], ["Shop", "https://shop.example.com"]],
    },
    def456: { name: "Host", text: "", icon: null, banner: null, players: 0, slots: 8,
      facts: [["Host name", "Host"], ["OneSync", "Off"]],
      links: [],
    },
    gone99: null,
  })
  for (const [token, status] of [[undefined, 401], ["expired", 401], ["visitor", 403], ["other-website", 403], ["no-identity", 403], ["limited", 502]]) {
    const refused = await list(token)
    assert.equal(refused.status, status, token)
    assert.equal(await refused.text(), "")
  }
  assert.equal((await list("admin", "POST")).status, 405)
})
