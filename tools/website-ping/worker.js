const CLIENT_ID = "1588664074303049809"
const ADMINS = ["1430646636539019424", "1290979703699542112"]

const SAVE = `INSERT INTO servers (code, first_seen, last_seen, pings) VALUES (?1, ?2, ?2, 1)
ON CONFLICT (code) DO UPDATE SET last_seen = excluded.last_seen, pings = pings + 1`
const LIST = `SELECT code, first_seen, last_seen, pings FROM servers
ORDER BY last_seen DESC, code LIMIT 1000`

const answer = (status, headers) => new Response(null, { status, headers })

async function save(request, env) {
  if (request.method !== "POST") return answer(405, { Allow: "POST" })
  const size = Number(request.headers.get("content-length") ?? NaN)
  if (!(size <= 200)) return answer(413)
  const code = (await request.json().catch(() => null))?.code
  if (typeof code !== "string" || !/^[a-z0-9]{4,12}$/i.test(code))
    return answer(400)
  await env.DB.prepare(SAVE).bind(code, Math.floor(Date.now() / 1000)).run()
  return answer(204)
}

async function list(request, env) {
  if (request.method !== "GET") return answer(405, { Allow: "GET" })
  const token = request.headers.get("authorization")
  if (!token?.startsWith("Bearer ")) return answer(401)
  const login = await fetch("https://discord.com/api/v10/oauth2/@me", {
    headers: {
      Authorization: token,
      "User-Agent": "DiscordBot (https://rust.fxserver.hu, 1.0)",
    },
  })
  if (login.status === 401) return answer(401)
  if (!login.ok) return answer(502)
  const { application, user } = await login.json()
  if (application?.id !== CLIENT_ID || !ADMINS.includes(user?.id))
    return answer(403)
  const { results } = await env.DB.prepare(LIST).all()
  return Response.json(results, { headers: { "Cache-Control": "no-store" } })
}

const pages = { "/admin/ping": save, "/admin/servers": list }

export default {
  async fetch(request, env) {
    const { pathname } = new URL(request.url)
    if (!Object.hasOwn(pages, pathname)) return answer(404)
    const address = request.headers.get("cf-connecting-ip") ?? ""
    if (!(await env.LIMIT.limit({ key: address })).success)
      return answer(429, { "Retry-After": "60" })
    return pages[pathname](request, env)
  },
}
