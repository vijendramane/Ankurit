# Ankurit server: Node → Rust (v9.0) — done

The whole server (`server.js` + `lib/`) is rewritten in Rust with the same API contract, so the phone app (`public/`) and all
existing tests work unchanged. The Node server stays in the repo as a one-line rollback (`vercel.json`) and for anyone who
prefers Node (`npm start`).

## Layout
- `Cargo.toml` (repo root, needed by Vercel's Rust runtime), `Cargo.lock`, `build.rs` (builds the list of `public/img` photos into the program)
- `src/lib.rs` — the router (one handler for every address, same order as the old `handler()`) + shared state
- `src/main.rs` — local / Docker / Render server (also serves `public/`): `cargo run --release`
- `api/rs.rs` — Vercel function: the same router wrapped in `VercelLayer`; `vercel.json` rewrites every `/api/(.*)` to `/api/rs?__path=$1`
- `api/node.js` — Node fallback function (off unless `vercel.json` points to it)
- `lib/agri-data.json` — the pesticide / fertiliser lists, read by both servers (Rust: `include_str!`, Node: `require`)

## Where each part went
| Part | Old (JavaScript) | New (Rust) | Checked by |
|---|---|---|---|
| settings, .env, keys, backups | server.js 11-53 | `config.rs` | api_test, vercel_rs |
| JSON + security headers, rate limits, origin check, client id | server.js 54-95 | `util.rs` | api_test |
| static files (ETag, 304, br/gzip, cache rules) | server.js 1365-1391 | `statics.rs` | ui_*, offline, update |
| AI proxy: Gemini streaming, key / model rotation, backups, cache, ai-check, status | server.js 96-358, 765-797 | `ai.rs` | api_test, ui_*, offline |
| news (RSS / Quintype, photos, categories) + full article text | server.js 360-561, 884-921 | `news.rs` | api_test, ui_routes |
| weather + geocode | server.js 563-606 | `weather.rs` | api_test |
| location names (Nominatim queue, BigDataCloud, Open-Meteo) | server.js 799-882 | `geo.rs` | api_test |
| crop photos (Commons, Wikipedia, own photos, photo library, candidates) | server.js 608-763 | `photos.rs` | api_test, vercel_rs |
| mandi prices (data.gov.in, trend, distance) | server.js 928-1113 | `mandi.rs` | api_test |
| schemes + scheme news (Google-checked AI) | server.js 1115-1255 | `schemes.rs` | api_test, ui_journeys |
| pesticide & fertiliser check | server.js 1257-1363 | `input.rs` | api_test, ui_input |
| banned / restricted lists, IRAC-FRAC-HRAC, govt prices | lib/agri-inputs.js | `agri.rs` + `lib/agri-data.json` | cargo test (golden), unit |
| online selling prices (safe fetch, page reading, matching) | lib/prices.js | `prices.rs` | cargo test (golden), api_test |
| JavaScript-style regular expressions (ASCII `\d \w \b`, look-arounds) | — | `jsre.rs` | cargo test |
| v9.1: AI settings per task, model choice rules, backup defaults | `AICONF` in server.js | `aiconf.rs` + `lib/ai-config.json` (one file, both servers) | cargo test, ai_params (both servers) |

## Rules that were kept
- Same URLs, JSON shapes, status codes, cache headers and environment variables.
- No secrets in logs or answers (error messages never contain addresses, which can carry keys).
- Shop and article pages: https only, public internet addresses only (checked again at every redirect and at DNS time), size and time limits.

## Code style
- `cargo fmt` (rules in `rustfmt.toml`) and `cargo clippy --all-targets` run clean. Run both before committing a Rust change.

## How it was checked
- Every existing test suite runs against the Rust server (`SERVER=rust` in the test runner): API, UI journeys, all 76 screens, XSS, offline, app updates, reload-loop guard.
- `cargo test`: unit tests + `tests/golden.rs`, which compares the Rust answers with the Node answers stored in `tests/golden.json`
  (157 pesticide / fertiliser cases, 34 pack sizes, brand words, 19 product matches, 19 shop pages, price-on-page checks, address checks).
  If you change `lib/agri-data.json` or `lib/prices.js`, run `node tools/make-golden.js` and then `cargo test`.
- The real Vercel function binary (`target/release/rs`) was started the way `vercel dev` starts it and answered in both URL forms
  (original address and `/api/rs?__path=…`), including streaming AI answers.
