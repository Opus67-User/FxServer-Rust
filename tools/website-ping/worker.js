const SAVE = `INSERT INTO servers (code, first_seen, last_seen, pings) VALUES (?1, ?2, ?2, 1)
ON CONFLICT (code) DO UPDATE SET last_seen = excluded.last_seen, pings = pings + 1`

const answer = (status, headers) => new Response(null, { status, headers })

export default {
  async fetch(request, env) {
    if (new URL(request.url).pathname !== "/ping") return answer(404)
    if (request.method !== "POST") return answer(405, { Allow: "POST" })
    const address = request.headers.get("cf-connecting-ip") ?? ""
    if (!(await env.LIMIT.limit({ key: address })).success)
      return answer(429, { "Retry-After": "60" })
    const size = Number(request.headers.get("content-length") ?? NaN)
    if (!(size <= 200)) return answer(413)
    const code = (await request.json().catch(() => null))?.code
    if (typeof code !== "string" || !/^[a-z0-9]{4,12}$/i.test(code))
      return answer(400)
    await env.DB.prepare(SAVE).bind(code, Math.floor(Date.now() / 1000)).run()
    return answer(204)
  },
}
