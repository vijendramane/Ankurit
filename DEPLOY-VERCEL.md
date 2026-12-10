# Deploy Ankurit on Vercel (update from version 1)

Version 1 was a plain Node server, so on Vercel only the pages were published and the AI had
nothing to answer it. From v4.1 the project has a `vercel.json` and an `api/` folder, so Vercel
runs the AI, news, weather, location and photo services as **Vercel Functions** (Mumbai region).

## v9.2 — update steps (opening screen and motion)
Same as v9.1 below, with the new zip: `Expand-Archive -Force $HOME\Downloads\Ankurit_v9.2.zip $HOME\Downloads\ankurit-v92`, then `robocopy $HOME\Downloads\ankurit-v92\ankurit C:\Users\vijen\Downloads\ankurit-repo /E /XD .git node_modules target /XF .env`, `git status` (no `.env`, no `target/`), `git add -A`, `git commit -m "Ankurit v9.2 - opening screen and motion"`, `git push`. No settings change. If you are coming from v9.0, also do the v9.1 checks below. Phones switch to v9.2.0 by themselves on the next open.

## v9.1 — update steps (AI settings, glass look)

**Update steps (Windows PowerShell)**
1. Unzip and copy as usual (robocopy never touches your `.env`):
   ```
   Expand-Archive -Force $HOME\Downloads\Ankurit_v9.1.zip $HOME\Downloads\ankurit-v91
   robocopy $HOME\Downloads\ankurit-v91\ankurit C:\Users\vijen\Downloads\ankurit-repo /E /XD .git node_modules target /XF .env
   ```
2. If you have not done it for v9.0: delete the 12 old `api/*.js` files (step 2 of the v9.0 section below). `api` must contain only `node.js` and `rs.rs`.
3. `git status` — `.env` and `target/` must **not** be listed. New files you will see: `lib/ai-config.json`, `src/aiconf.rs`, `tools/set-version.js`, `rustfmt.toml`. Then:
   ```
   git add -A
   git commit -m "Ankurit v9.1 - AI settings for new models, glass look"
   git push
   ```

**Check your Vercel Environment Variables once** (Settings → Environment Variables). No new variable is needed, but old values can hold the new version back:
- `GEMINI_MODEL` — best **empty / deleted**: the server now picks the newest Flash models your key can use, with the right settings for each. Delete it if it says `gemini-2.0-…` or `gemini-1.5-…` (those models are switched off).
- `OPENAI_MODEL` — if it says `llama-3.3-70b-versatile` (retired by Groq), change it to `openai/gpt-oss-120b` or delete it. (With Groq's address the server already moves to the new default by itself, but the log will remind you each hour.)
- `AI_TIMEOUT_SEC` — can be deleted. Each kind of question now has its own wait time in `lib/ai-config.json`; this setting can only make waits longer.
- Keys stay as they are (keep them as **Sensitive** variables; never put them in GitHub).

**After the deploy:** open `https://<your-site>/api/status` (`"ai":true`) and, if you set `ADMIN_TOKEN`, `/api/ai-check?token=…` — it shows the model that answered. Phones switch to v9.1.0 by themselves the next time the app is opened (no reinstall).

## v9.0 — the server is now Rust (read this first)

**What changed on Vercel**
- One Rust function, `api/rs.rs`, answers every `/api/` address (`vercel.json` rewrites `/api/(.*)` to `/api/rs?__path=$1`).
- The 12 small `api/*.js` files are gone. `api/node.js` is the old Node.js server, kept only so you can go back quickly.
- Vercel builds the Rust function by itself from `Cargo.toml` (Vercel's native Rust runtime — **still marked beta by Vercel**). No new settings and the **same environment variables**.
- The first deploy takes longer (Rust compiles, about 3–6 minutes). Later deploys reuse Vercel's build cache.

**Update steps (Windows PowerShell)**
1. Unzip and copy as usual:
   ```
   Expand-Archive -Force $HOME\Downloads\Ankurit_v9.0.zip $HOME\Downloads\ankurit-v9
   robocopy $HOME\Downloads\ankurit-v9\ankurit C:\Users\vijen\Downloads\ankurit-repo /E /XD .git node_modules target /XF .env
   ```
2. **Delete the 12 old function files** (robocopy does not delete files). If they stay, Vercel keeps answering with them (Node) instead of Rust:
   ```
   cd C:\Users\vijen\Downloads\ankurit-repo
   git rm api/ai.js api/ai-check.js api/article.js api/cropimgs.js api/geosearch.js api/mandi.js api/news.js api/photocands.js api/revgeo.js api/schemes.js api/status.js api/weather.js
   ```
   Afterwards `api` must contain only `node.js` and `rs.rs`.
3. `git status` — make sure `.env` and `target/` are **not** listed. Then:
   ```
   git add -A
   git commit -m "Ankurit v9.0 - Rust server"
   git push
   ```

**Check after the deploy**
- Vercel → Deployments → the new deployment → **Functions**: you should see `api/rs.rs` (and `api/node.js`).
- Open `https://<your-site>/api/status` → `{"ai":true,…}`. Then open the app and try news, weather, an AI answer and the pesticide check.
- Vercel → **Logs**: the Rust server's own lines start with `[ankurit]`.

**Going back to the Node.js server (one line)**
In `vercel.json` change `"destination": "/api/rs?__path=$1"` to `"destination": "/api/node?__path=$1"`, then commit and push.
To move back only one feature, add a line *above* the catch-all, for example
`{"source": "/api/ai", "destination": "/api/node?__path=ai"}`.

**If the Rust build fails on Vercel** (for example if Vercel changes its beta Rust runtime): switch to the Node server as above — the app keeps working while you look at the build log.

## 1. Put the new files in your GitHub repo
1. Open the folder on your computer that is connected to your GitHub repo (the one with the hidden `.git` folder).
2. Delete the old app files there **except** the `.git` folder (and your `.env` if you have one).
3. Copy **everything** from the new `ankurit` folder into it — including `api/`, `vercel.json`, `server.js`, `public/`.
   The repo root must now contain `vercel.json`, `server.js`, `package.json`, `api/` and `public/`.
4. Make sure `.env` is **not** uploaded (it is listed in `.gitignore`).
5. Push:
   ```
   git add -A
   git commit -m "Ankurit v4.1 - Vercel functions, AI backups, news, weather, location"
   git push
   ```

## 2. Check the Vercel project settings (one time)
Vercel dashboard → your project → **Settings**:
- **Build and Deployment** → Framework Preset: **Other**. Leave Build Command and Output Directory empty / default (`vercel.json` sets Output Directory to `public`). Root Directory: the folder that holds `vercel.json` (usually empty = repo root).
- **Functions** → make sure **Fluid Compute is ON** (default for projects made after April 2025). It lets AI answers run up to 120 s.
- **Environment Variables** → add (tick *Production* and *Preview*):

| Name | Value |
|---|---|
| `GEMINI_API_KEY` | your Gemini key (or several: `key1,key2,key3`) |
| `GEMINI_API_KEY_2` … `_4` | optional extra Gemini keys |
| `GROQ_API_KEY` | optional free backup (recommended) |
| `MISTRAL_API_KEY` | optional free backup |
| `OPENROUTER_API_KEY` + `OPENROUTER_MODEL` | optional |
| `AI_WEB_SEARCH` | optional, `true` |
| `DATA_GOV_API_KEY` | needed for **बाजारभाव** (free from data.gov.in → My Account → API key) |
| `AI_FAST` | optional, `groq` = chat answers from Groq first (fastest) |

**Schemes (योजना) live check** uses Gemini's *Grounding with Google Search*. If your key's project doesn't allow it, the app still works but marks the list "not checked today". **Vercel Hobby allows 12 functions — v6 uses exactly 12 files in `api/`; don't add more.**

Do **not** set `PORT` on Vercel.

## 3. Redeploy
Pushing to GitHub starts a new deployment automatically. If you changed environment variables
after the last push: **Deployments** → latest → ⋯ → **Redeploy** (variables only apply to new deployments).

## 4. Test
1. `https://YOUR-APP.vercel.app/api/ai-check` → should show `"ok": true` and which keys/backups work.
2. `https://YOUR-APP.vercel.app/api/news` → a list of news (first load can take ~10 s, then it is cached).
3. Open the app → ⋮ → *Use my current location* — GPS works on Vercel because the link is **https**.
4. Try Crop Doctor, a crop guide and the chat.

## If something is wrong
| Problem | Fix |
|---|---|
| `/api/ai-check` gives 404 | The `api/` folder or `vercel.json` was not pushed, or Root Directory points to the wrong folder. |
| "AI is not set up yet" / `ok:false, No AI key` | Environment variable name is wrong or you did not redeploy after adding it. |
| Build error about `maxDuration` | Turn on Fluid Compute (Settings → Functions), or change `120` to `60` in `vercel.json`. |
| Gemini "busy" or "free limit reached" | Add more Gemini keys and a free `GROQ_API_KEY`. |
| See what happened | Vercel → your project → **Logs** (every `[ankurit]` line from the server appears there). |
| Own crop photos | Put them in `public/img/crops/<crop-id>.jpg`, push again. |

Running on your own computer still works the same: `npm start` → http://localhost:3000

## Optional (v8): private AI health check
Add an Environment Variable `ADMIN_TOKEN` with any secret word (e.g. a long random password), then open
`https://<your-site>.vercel.app/api/ai-check?token=<that word>` to see whether your AI keys work. Without the token the page says "not found" to everyone else.

## v8.2 — pesticide & fertilizer check, faster opening
- **Nothing new to set up.** No new environment variables are needed. The new address `/api/input` is answered by the existing
  `api/schemes.js` function through a rewrite in `vercel.json`, so the project still has exactly **12 functions** (Hobby limit).
- Copy the new `lib/` folder too (robocopy `/E` does this). `vercel.json` changed (new `rewrites` block) — push it.
- The check uses Gemini *Grounding with Google Search* (same as Schemes). Each check uses up to 2 searches; answers are cached
  on Vercel's network for 6–12 hours, so the same product checked again by any farmer costs nothing.
- After deploy, open these once to see real data:
  - `https://YOUR-APP.vercel.app/api/input?mode=info&q=Coragen&crop=tomato&cropn=Tomato&lang=mr`
  - `https://YOUR-APP.vercel.app/api/input?mode=prices&q=Coragen&tech=Chlorantraniliprole%2018.5%25%20SC`
  The second one lists only prices that were confirmed on the shop's own page. If it is empty, the shops may have blocked the
  server or changed their pages — the app then shows "search on BigHaat / AgroStar / Amazon" buttons instead of a guess.
- The app now opens from the phone's saved copy. After you push a new version, phones get it in the background and use it
  on the next open (or at once if the farmer has not touched anything yet). **Always change the version in `public/sw.js`
  (`V = ...`), the `?v=` numbers in `public/index.html` and the file list in `sw.js` when you change any file in `public/`.**
