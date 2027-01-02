# Website ping

Every server on the [public FiveM list](guide.md#public-server-list) tells the FxServer-Rust website once a minute that it is running. To turn it off, add this to `server.cfg`. It also works in the console of a running server.

```cfg
set sv_websitePing false
```

## What is sent

One HTTPS request a minute to `https://rust.fxserver.hu/admin/ping`, for example:

```json
{"code": "abc123"}
```

- `code` is the join code from `https://cfx.re/join/abc123`, which the public list shows too.
- The website stores the code, the first and last time it was seen and the number of pings. It does not store IP addresses, player data or server settings. The IP address is only used to limit the number of requests.
- A server in Local mode, with `sv_master1 ""`, without a join code or built from source sends nothing.
- The first ping comes a minute after the start. The console shows a message then.
- A failed ping is skipped and does not affect the server.

## Run the receiver

The website is on GitHub Pages, which cannot receive or store anything. So Cloudflare stands in front of it: the Worker in `tools/website-ping` answers `/admin/ping` and `/admin/servers` and keeps the codes in a D1 database, and GitHub still answers every other address.

1. Create a Cloudflare account and add `fxserver.hu` to it. Check that Cloudflare copied all DNS records, and that the `rust` record of the website is **Proxied** (orange cloud). Without that the Worker gets no pings.
2. At the domain registrar, replace the name servers with the two that Cloudflare shows. Wait until Cloudflare calls the domain active.
3. In Cloudflare under **SSL/TLS**, set the mode to **Full**. With **Flexible** the website redirects forever.
4. In `tools/website-ping`, log in, publish the receiver and create the table:

```sh
npx wrangler login
npx wrangler deploy
npx wrangler d1 execute DB --remote --file schema.sql
```

The deploy creates the database and writes its ID to `wrangler.toml`. Commit that line.

## See the servers

Open `https://rust.fxserver.hu/admin` and log in with Discord. The Worker checks the login with Discord and answers only the accounts in `ADMINS` in `worker.js`. Keep that list the same as `adminIds` in the website.

The page shows the logo, name, description and players of each server. A click on a server opens more, such as its Discord, other links, owner, tags and version. The Worker reads them from the public FiveM list with the join code, because that list does not answer browsers on other websites. Nothing of it is stored, so a server that is no longer on the list appears with its join code only.

After a change to `worker.js`, run `npx wrangler deploy` in `tools/website-ping` again.

The same list without the website, here the servers of the last five minutes:

```sh
npx wrangler d1 execute DB --remote --command "SELECT 'https://cfx.re/join/' || code AS link, datetime(first_seen, 'unixepoch') AS first_seen, datetime(last_seen, 'unixepoch') AS last_seen, pings FROM servers WHERE last_seen > unixepoch() - 300 ORDER BY last_seen DESC"
```

## Limits

- The free Cloudflare plan allows 100,000 requests and 100,000 database writes a day. One server needs 1,440, so it is enough for about 69 servers that run all day. Above that, pings are lost until midnight UTC.
- The free plan lets the Worker make 50 requests per page view, so only the 45 servers with the latest ping get a name and logo.
- One IP address can send about 60 pings a minute.
- Anyone can send a made-up code, so the list is a hint and not proof that a server runs FxServer-Rust.
