const CLIENT_ID = "1588664074303049809"
const ADMINS = ["1430646636539019424", "1290979703699542112"]

const CFX = "https://frontend.cfx-services.net/api/servers/single/"
const PICTURES = "https://cfx-server-metadata.cfx-services.net/"
const MAX_DETAILS = 45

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

const plain = (text) => String(text ?? "").replace(/\^\d/g, "").trim()

const picture = (url) => (String(url).startsWith(PICTURES) ? url : null)

function link(value) {
  const text = plain(value)
  const url = /^discord\.(gg|com)\//i.test(text) ? `https://${text}` : text
  return /^https?:\/\/\S+$/i.test(url) && URL.canParse(url) ? url : null
}

function links({ vars, ownerProfile }) {
  const own = Object.entries(vars)
    .filter(([name]) => !/^(icon_url|banner_|sv_|discord_link$)/.test(name))
    .map(([name, value]) => [plain(name), link(value)])
  return [
    ["Discord", link(vars.discord_link)],
    ...own,
    ["Owner on the Cfx.re forum", link(ownerProfile)],
  ].filter(([, url]) => url)
}

function facts(Data) {
  const { vars } = Data
  const build = vars.sv_enforceGameBuild || vars.sv_defaultGameBuild
  return [
    ["Host name", Data.hostname],
    ["Owner", Data.ownerName],
    ["Most players", vars.peak_players],
    ["Game type", Data.gametype],
    ["Map", Data.mapname],
    ["Language", vars.locale],
    ["Tags", vars.tags?.split(",").join(", ")],
    ["Resources", Data.resources?.length],
    ["Server version", Data.server],
    ["Game build", build],
    ["OneSync", vars.onesync_enabled === "true" ? "On" : "Off"],
    ["txAdmin", vars["txAdmin-version"]],
  ]
    .map(([label, value]) => [label, plain(value)])
    .filter(([, value]) => value)
}

async function details(code, signal) {
  try {
    const response = await fetch(CFX + code, { signal })
    const { Data } = await response.json()
    const { icon_url, sv_projectName, sv_projectDesc } = Data.vars
    return {
      name: plain(sv_projectName) || plain(Data.hostname),
      text: plain(sv_projectDesc),
      icon: picture(icon_url),
      banner: picture(Data.vars.banner_detail),
      players: Number(Data.clients) || 0,
      slots: Number(Data.sv_maxclients) || 0,
      facts: facts(Data),
      links: links(Data),
    }
  } catch {
    return null
  }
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
  const signal = AbortSignal.timeout(8000)
  const servers = await Promise.all(
    results.map(async (server, index) => ({
      ...server,
      details: index < MAX_DETAILS ? await details(server.code, signal) : null,
    })),
  )
  return Response.json(servers, { headers: { "Cache-Control": "no-store" } })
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
