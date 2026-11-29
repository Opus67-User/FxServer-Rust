# FxServer-Rust

Korai Rust-alap a FiveM szerveroldali komponenseihez. Az első verzió egy
Tokio és Axum alapú HTTP-szolgáltatás, amely betölti a szerverbeállításokat,
felderíti az erőforrásokat és JSON-ban ad állapotinformációt.

## Indítás

Futtasd a repó gyökerében az aktuális stabil Rust eszközkészlettel.

```sh
cargo run --locked
```

A szerver alapértelmezésben a `127.0.0.1:30120` címen figyel. A beállítások a
[`server.toml`](server.toml) fájlban vannak. Másik konfiguráció megadásához
használd a `cargo run --locked -- útvonal/server.toml` parancsot. A
`resources_dir` relatív útvonala a konfigurációs fájl mappájából indul.
A szolgáltatás Ctrl+C-vel állítható le.

## Állapotlekérdezés

| HTTP-végpont | Válasz |
| --- | --- |
| `GET /healthz` | A HTTP-szolgáltatás állapota. |
| `GET /info.json` | Verzió, konfigurált játékoslimit és az induláskor felderített erőforrások a `discoveredResources` mezőben. |
| `GET /dynamic.json` | Szervernév, játékmód, térkép, játékoslimit és az aktuális játékosszám. |
| `GET /players.json` | Üres játékoslista a prototípus jelenlegi állapotában. |

A végpontokat böngészőből is megnyithatod. PowerShellből például így kérheted
le a szerver adatait.

```powershell
Invoke-RestMethod http://127.0.0.1:30120/info.json
```

Az erőforrás-felderítés a megadott gyökérben és a szögletes zárójelű
csoportmappákban keresi az `fxmanifest.lua` és a régi `__resource.lua`
fájlokat. A mellékelt `example` erőforrás indításkor megjelenik a felderített
listában. A klienskapcsolat, a játékszinkron és a szkriptek futtatása későbbi
fejlesztési lépés.

A végpontnevek és a manifestfájlok referenciái a Cfx.re dokumentációban
találhatók. [Végpontok](https://docs.fivem.net/docs/server-manual/proxy-setup/) · [Erőforrásmanifest](https://docs.fivem.net/docs/scripting-reference/resource-manifest/resource-manifest/)

## Ellenőrzés

```sh
cargo fmt --all -- --check
cargo test --locked
cargo clippy --locked --all-targets -- -D warnings
```
