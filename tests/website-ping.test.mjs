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
      }),
    },
  }
  const send = async (body, { path = "/ping", method = "POST", ip = "192.0.2.1", length } = {}) => {
    const headers = { "cf-connecting-ip": ip }
    if (body !== undefined) headers["content-length"] = String(length ?? Buffer.byteLength(body))
    const request = new Request(`https://api.fxserver.hu${path}`, { method, headers, body })
    return (await worker.fetch(request, env)).status
  }
  const rows = () => database.prepare("SELECT * FROM servers ORDER BY code").all()
  return { send, rows }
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
  assert.equal(await send(code, { path: "/" }), 404)
  assert.equal(await send(undefined, { method: "GET" }), 405)
  assert.equal(await send(code, { ip: "192.0.2.66" }), 429)
  assert.deepEqual(rows(), [])
})
