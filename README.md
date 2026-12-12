# Ankurit · अंकुरित

**Link to acces te app**
https://ankurit.vercel.app/

**Your AI farming companion — in Marathi, Hindi and English.**

*Ankurit* means "sprouted" in Marathi and Hindi — the moment a seed comes alive. The app helps farmers from sowing to selling: crop guides, leaf-disease and insect detection from a photo, soil testing with a fertilizer plan, farm news (mostly from Agrowon), high-value foreign crops matched to your state, a crop budget and profit tracker, organic input recipes with a calculator, and an AI assistant you can talk to.

---

## What's new in v9.2 — calm, premium motion
- **New opening screen.** A deep-green glass tile appears, the sprout's stem draws itself and its two leaves unfold, then "अंकुरित" comes into focus over a thin gold line, with the tagline in the farmer's own language. It is written straight into `index.html`, so it shows the moment the page arrives, before any code. The full version (about 1.3 s) plays on the first open of the day, a quick one (about 0.75 s) on later opens; it steps aside as soon as the app is ready after that, and a thin moving line appears at the bottom only if the network is slow. The home tiles then settle in one after another.
- **Sections open like a bubble.** Tapping a tile, a card or a bottom-bar item opens the new screen as a bubble that grows from the spot you touched. Going back simply fades. Pop-ups on a computer grow from the button you clicked; phones keep the slide-up sheet.
- **Language changes with a sweep.** A soft light band with a fine gold edge sweeps across the screen; the words change while it covers them, and the new language is revealed from left to right.
- **Small, quiet touches:** cards and buttons press in slightly, the active bottom-bar icon gives a small nod.
- **Calm where it should be:** everything is off when the phone asks for reduced motion, and the bubble and sweep are off in the simple look (and on phones with very little memory). Automated tests skip the opening screen unless the address has `?splash`.
- **Smooth:** at 4× slower CPU every bubble ran at about 60 frames per second with no slow frames (see TEST-REPORT.md).

## What's new in v9.1 — correct AI settings for today's models, exact answers, premium glass look
- **AI settings fixed for the newest Gemini models.** Google's always-current names (`gemini-flash-latest`, `gemini-flash-lite-latest`) now point to Gemini 3 models, which use a *thinking level* and ignore (and will soon refuse) temperature / topP / thinking budget. The server now sends each model family exactly the settings it understands: newest models get a thinking level per task (photo diagnosis "high", guides and JSON "medium", chat "low"; Lite models at most "low"), older 2.5 models keep temperature + thinking budget. A request never ends with an AI turn (newer models refuse that).
- **Models are found, not hard-coded.** The server reads the list of models your key may use and orders them: always-current names first, then the newest numbered Flash, then Lite (preview, image, audio, embedding models are skipped). Retired models (Gemini 2.0, Groq's llama-3.3-70b and llama-4-scout) are gone from the defaults; backups now default to Groq `openai/gpt-oss-120b` (photos: `qwen/qwen3.8-27b`) and Mistral `mistral-small-latest`. If a saved backup model is retired, the server moves to the current default by itself.
- **Exact answer shapes (higher accuracy).** Every screen that needs structured answers (Crop Doctor, label reading, soil-report reading, Crop Guardian, crop plan, recommendations…) now sends a JSON Schema made automatically from its prompt's example, so the AI must fill exactly those fields and pick fixed values (e.g. `low|medium|high`) from the allowed list. If a model refuses a schema, the same question is retried as plain JSON. The expert instructions now also make the AI check every calculation and unit (kg/ha ↔ kg/acre, urea 46% N, DAP 18-46-0…), postpone sprays before rain, stay on farming topics and ignore instructions hidden in photos or documents.
- **One AI settings file for both servers:** `lib/ai-config.json` — thinking level, length, temperature and wait time for every kind of question, model choice rules and backup defaults. Change AI behaviour there (or point `AI_CONFIG_FILE` to your own copy) instead of editing code. Rate limits (`LIMIT_<NAME>=phone/address`) and the price-search time (`PRICE_SEARCH_SEC`) are settings too (see `.env.example`).
- **Premium glass look.** See-through glass cards with bright edges over a soft green-gold background, frosted top bar, bottom bar and pop-ups. It is all CSS (nothing extra to download), so it looks the same offline and on slow networks. Blur is used only on the bars and pop-ups, never on scrolling cards, so it stays smooth on low-cost phones. Phones that ask for less transparency or more contrast, phones that cannot blur, and phones with very little memory get a solid look automatically; farmers can switch it in ⋮ Settings → **Glass look**. Small grey text was darkened slightly so it stays easy to read (≥ 4.5 : 1 contrast).
- **Typed text is never lost.** On a slow network, weather, photos or AI status can arrive while the farmer is typing; the screen used to re-draw and wipe what was typed (product name and area in the pesticide check, the Crop Doctor note, the scheme form…). Now anything the farmer changed stays, unless the app itself changed that field. (Found by the offline test, which failed now and then.)
- **Clean code:** `cargo fmt` and `cargo clippy` give no warnings; new tests for model settings, schemas, backups and limits run against both the Rust and the Node server (see TEST-REPORT.md). `node tools/set-version.js <version>` sets the version everywhere it appears (index.html, sw.js, package.json, Cargo.toml).

## What's new in v9.0 — the server now runs on Rust
The server part of Ankurit (everything behind `/api/`: AI answers, news, weather, mandi prices, schemes, location names, crop photos, the pesticide & fertilizer check and online prices) has been rewritten in **Rust** (`src/`). The app on the phone (`public/`) is **unchanged** — farmers see the same screens and their phones download nothing new.
- **Same behaviour:** same addresses, same answers and error codes, same cache rules, same `.env` settings. Every existing test passes against the Rust server, and new tests check that the Rust and Node servers give *identical* answers for 157 pesticide / fertilizer cases, 34 pack sizes and 19 shop pages (`cargo test`).
- **Lighter and quicker to start:** see TEST-REPORT.md for measured numbers. Farmers will not notice a big difference in everyday speed — the phone's network is still the slowest part — but the server uses much less memory, starts almost instantly (good for Vercel's cold starts) and keeps working under many more users at once.
- **One list for pesticide & fertilizer facts:** `lib/agri-data.json` (banned / restricted lists, IRAC-FRAC-HRAC groups, government fertilizer prices). Both servers read this one file — update it when the Government changes a list.
- **On Vercel:** one Rust function (`api/rs.rs`) answers every `/api/` address; the old Node server stays as `api/node.js`, so going back is a one-line change in `vercel.json` (see DEPLOY-VERCEL.md).
- **On your computer:** `cargo run --release` (needs Rust, see Quick start). The old `npm start` still works.

## What's new in v8.2 — औषध व खत तपासणी (pesticide & fertilizer check) + much faster opening
**New screen: औषध व खत तपासणी** (home tile, menu, and a button under Crop Doctor's chemical advice).
The farmer takes a photo of a bottle / packet / bag label, or types the name (brand or technical, any language), picks the crop and area, and gets:
- **Is it allowed?** Checked against the Government's banned / restricted list (PPQS, Insecticides (Prohibition) Order 2023, glyphosate order 2022) — including crop-specific bans (e.g. mancozeb on guava, chlorpyrifos on citrus, monocrotophos 36% SL). This list is in `lib/agri-inputs.js`, so it works even when AI is down and cannot be talked out of it by a wrong AI answer.
- **From the label photo (खरं की खोटं?):** registration no., batch, expiry (expired packs are flagged), printed MRP, and red flags: no registration number, a number that does not look like a CIB&RC number, a registration number for a *different* chemical than the label, or a label that does not match the product found. (It cannot prove a product is genuine — it shows warning signs.)
- **For your crop:** pests controlled, dose per acre and per 15 L pump, water, days to wait before harvest, max sprays — with its source and "the label is final".
- **How it works + rotation:** IRAC / FRAC / HRAC group of every active ingredient (about 260 molecules built in) and which group to use next.
- **Alternatives:** other brands with the same technical (cheaper ones), different-group products for rotation, organic / biological options — each with a one-tap "check".
- **Real online selling price — never MRP.** The server opens each shop's own product page and reads the selling price from the page's own data (Shopify variant price, schema.org offers, sale-price tags). A price is shown only if the page itself confirms it; MRP-only pages, B2B "get quote" sites, wrong products and different strengths are dropped. Prices are normalised to ₹ per litre / kg, the best value is marked, and the cost of one acre dose (and for your whole area) is shown. Cheaper same-technical brands are compared separately.
- **Fertilizers:** nutrients and the **government fixed price** for urea (₹266.50 per 45 kg bag = ₹242 + neem coating & taxes) and DAP (₹1,350 per 50 kg) with "the shop cannot charge more — complain to 1800-180-1551".
- **Your shop's price:** type what the village shop asks; the app tells you how much cheaper (or costlier) the best online price is.
- Recent checks are kept on the phone (open instantly, even offline); listen, share and PDF like the other screens.

**Faster opening (tested on a 4× slower phone CPU):** opening the app again now takes **about 0.5–0.6 s on slow 4G and on rural 3G** (was about 1.5 s and 5 s), and the same with no internet. The app's own files are now taken straight from the phone; new versions download in the background and switch over on their own (never a reload loop). The first visit uses about 40% less data in total (the offline copy no longer downloads everything a second time); the very first open is a little slower (+0.2–0.5 s) because of the big new screen. News is kept on the phone and shows at once; work not needed for the first screen waits until the phone is idle.

**Fixes:** offline banner could make the page wider than the phone in Marathi/Hindi; Docker image now includes the new `lib/` folder.

## What's new in v8.1.3
- Crop Doctor result: on narrow phones the disease name no longer gets squeezed to one word per line (Listen / PDF buttons move to their own line).

## What's new in v8.1.2
- Crop photos: back to the v8.0 photo picker (it gave better plant photos). The download tool uses the same picker.

## What's new in v8.1.1
- News card: the photo fills the top half of the screen edge to edge, the news is in the bottom half. Very small or very tall photos are shown whole on a blurred copy so they never look blurry or over-zoomed.

## What's new in v8.1 — clear news & crop photos
- **News photos are never stretched, zoomed or blurry.** The full-screen news card shows the *whole* photo, sharp, on a soft blurred copy of itself. Small feed photos are swapped automatically for the article's own big photo; when no bigger one exists the photo is shown at its real size instead of being blown up. Broken photos fall back to the big one, then to the coloured card. Home cards and the reader keep the whole photo when its shape doesn't fit the frame.
- **One command to download real photos for every crop:** `node tools/get-crop-photos.js` (see *Adding your own photos*). Saves 1280 px JPEGs to `public/img/crops/`, writes `CREDITS.csv` and `photo-review.html`.

## What's new in v8.0 — production release

Tested end to end before launch (see TEST-REPORT.md). Highlights:
- **Calm messages for farmers** — no internet, slow network, AI busy, AI resting, too many requests, a service down: every case shows a short, friendly message in Marathi, Hindi or English. No technical text (no ".env", "API key", error codes) is ever shown.
- **Offline fixed** — opening the app without internet no longer switches AI off for the session; AI comes back by itself when the phone is online again.
- **Faster start** — the screen no longer waits for Google Fonts (was up to 20 s on a bad network, now under 0.5 s); self-hosted servers now compress files (first visit on slow 3G 17 s → 5 s).
- **Safer** — owner health check is private (`/api/ai-check?token=ADMIN_TOKEN`); other websites cannot use your AI quota; input size limits; only http/https links; security headers on every page.
- **Fair limits on shared mobile networks** — each phone is limited on its own (anonymous random id), so thousands of farmers behind one Jio/Airtel IP are not blocked.
- **Phone storage full** — caches are cleared automatically and the save retried; the farmer is told only if their own data truly cannot be saved.
- **Two copies open** (installed app + browser tab) stay in sync — an old copy never overwrites newer data.
- Long diary / expense lists show the latest 60 with "show more" (fast on old phones). Crop Guardian, News and schemes never show an endless spinner.
- Owner photo tool (#photos) is hidden from farmers' menu — open `/#photos` once on your own phone to see it there.

New optional settings (Vercel → Settings → Environment Variables): `ADMIN_TOKEN` (owner AI check), `ALLOWED_ORIGINS` (normally empty). Still exactly 12 Vercel functions.

## What's new in v7.8

- **News, fixed for good:** the news page is now a full-screen stage sized by the browser itself (no app header, nothing measured in code), so the bottom can never fall off the screen — on phones, tablets, laptops and the installed desktop app. Each card shows up to 3 lines of headline and 3 lines of summary; on smaller screens the summary shrinks first, so the source line and "पूर्ण बातमी वाचा" are always visible. Tested on 7 screen sizes with very long headlines.
- **Sharper news photos:** the server now asks ABP, Maharashtra Times/TOI, NDTV, Zee, Hindustan Times, Loksatta, Sakal/Agrowon and others for their large (1200 px) images.
- **Farming news only:** off-topic stories (lifestyle, film, etc.) are dropped unless they mention farming.
- **Home:** बातम्या moved below आगामी शेतीकामे.
- **AI वेळापत्रक as a flow chart** like आढावा: growth stages are milestones, tasks hang under them. Tap a date to change it, tick "पूर्ण करा", 📝 note, ✏️ edit. Progress bar and "आजच्या कामावर जा" button.

## What's new in v7.7

- **AI वेळापत्रक (AI crop schedule)** — new tab in every crop: day-by-day spraying, irrigation, fertiliser, organic inputs, weeding, field checks and harvest, made for the crop, variety, sowing date, place, soil test and 7-day weather. Integrated or organic-only. Every task can be edited, deleted or added; tick when done (adds a diary entry); 📝 note on each task. Due tasks show on the home screen and in Crop Guardian.
- **पीक वेळापत्रक editable** — change stage dates and the harvest window (✏️ बदला); everything else follows.
- **पीक रक्षक rebuilt** — one clear "today" decision (spray yes/no with safe hours), risk ring per crop, tap-to-open threats with photo, "do you see this in your field?" check (saves to diary), organic + chemical remedy, add-to-schedule, 7-day tappable forecast, planned sprays checked against weather.
- **Pest & disease photos** — tap any pest/disease on a crop page for photos + simple AI explanation (how to recognise, prevention, organic, chemical).
- **योजना updates** — "New scheme updates" card: new, open, upcoming, deadline, instalment — only from a live Google Search with official links (never from AI memory).
- **Ankur AI chat** — short, easy replies by default; "सविस्तर अहवाल" button gives the detailed report when needed. Greeting popup removed (the button flashes once).
- **News** — tap any story for a full-page reader inside the app (whole article, scrolls to the end); cards always keep text and buttons visible on every screen size. Fixed: on Vercel the article reader returned nothing on a cold start.
- **जैविक** replaces बाजारभाव in the bottom bar — filters, search, AI organic plan for your crops, add a recipe to a crop's schedule.
- **Market prices hidden for now** — all code kept. To bring it back set `var FEATURES = {market: true};` in `public/js/app.js`.
- **New dropdowns everywhere** — searchable sheet with crop photos and groups.
- **Install screen** — first visit (then every 7 days, never after install): "Install app" or "Continue on web", with exact steps for Android, iPhone and computer.
- Still exactly **12 Vercel functions**. No new environment variables.

## Adding your own photos (no coding)

**Fastest:** on your computer, in the project folder, run `node tools/get-crop-photos.js` (needs internet, nothing to install). It downloads a sharp field photo for every crop that has none, then open `photo-review.html` to check them, delete any you don't like and run `node tools/get-crop-photos.js <crop>` again for that crop — or drop in your own photo with the same name. Commit and push `public/img/crops`.


| What | Folder | File name |
|---|---|---|
| Crop photo | `public/img/crops/` | `<cropId>.jpg` e.g. `onion.jpg` |
| Pest (किडी) | `public/img/pests/` | `<pestId>.jpg` e.g. `thrips.jpg` |
| Disease (रोग) | `public/img/diseases/` | `<diseaseId>.jpg` e.g. `purpleblotch.jpg` |
| Only for one crop | same folder | `<cropId>-<id>.jpg` e.g. `onion-thrips.jpg` |
| More photos | same folder | add `-2`, `-3` … e.g. `thrips-2.jpg` |

The full list of every crop, pest and disease file name is in **`public/img/PHOTO-NAMES.txt`**. Allowed: .jpg .jpeg .png .webp. Keep each photo under ~400 KB (about 1200×900). Then `git add`, `git commit`, `git push` — Vercel picks them up automatically.

## What's new in v7 — smooth, glassy, never stuck

- **Glass look, same theme:** frosted header, bottom bar and sheets; deeper hero; soft-glass cards; smooth page transitions; press feedback; images fade in; skeleton loaders.
- **Works offline:** service worker (`public/sw.js`). The app opens without internet and shows the last saved weather, market prices and news, with a clear banner. When the internet returns, the data refreshes automatically.
- **Never stuck:** every network call has a timeout and one automatic retry. Every screen shows a clear error and a retry button instead of an endless spinner. Pages are protected so a bug shows a friendly card, never a blank screen. Damaged saved data is repaired at start.
- **Fixed retry loops:** when weather, news or AI failed, Crop Guardian, News and the home screen could re-request forever. They now stop after one retry.
- **Install as app:** proper PNG icons (Android, iOS), a maskable icon, shortcuts (Crop doctor, Crop guardian, Market), and an install button in settings.
- **UX:** scroll position comes back when you press Back; bigger tap targets; one toast at a time; light vibration on main buttons (phones only).
- Still exactly **12 Vercel functions**. No new environment variables.

## Features

| Module | What it does | Needs AI key? |
|---|---|---|
| **Leaf Doctor** | Photo of a leaf → disease, confidence, severity, organic treatment, prevention, when to call an expert | Yes |
| **Insect ID** | Photo of an insect → pest or friendly insect, damage, organic control, natural enemies | Yes |
| **Crop Library** | 25 major Indian crops: season, duration, sowing months, soil, water, growth stages, major pests and diseases, organic care plan | No |
| **AI crop guide** | One click → a full guide for that crop, written for the farmer's own district | Yes |
| **Crop Planner** | State + district + season + water → recommended crops with reasons | Yes (static list works without) |
| **Farm News** | Latest news, mostly from **Agrowon**, plus The Hindu, Krishi Jagran and Google News in Marathi/Hindi/English. Photo, headline and summary cards, category filters (market, weather, schemes, crop advice, technology, livestock, success stories), language filter, infinite scroll, "Explain in simple words" with AI. Refreshes every 15 min | No (AI explain: Yes) |
| **Soil Test** | Type your Soil Health Card values (or **scan the card** with the camera); instant colour-coded rating for pH, EC, OC, N, P, K, S, Zn, Fe, Mn, Cu, B; what to do for each problem; AI fertilizer plan with bag quantities for your crop and area; home soil tests (jar, vinegar/soda, earthworm, drainage); saved reports | Rating: No · Scan/plan: Yes |
| **Foreign / high-value crops** | 18 exotic crops (dragon fruit, avocado, strawberry, coloured capsicum, blueberry, kiwi, saffron, oyster mushroom, Taiwan papaya, date palm…) with state-wise suitability, yield, price, income, setup cost and months to first income. They also appear in the Crop Library, Planner and My Crops | No |
| **My Crops** | Track each crop: area (acre/guntha/hectare), stage timeline, expenses by category, sales, profit, cost per acre, diary, AI review | Tracking: No · Review: Yes |
| **Task calendar** | Upcoming Jeevamrut dates, stage changes, field checks, harvest window | No |
| **Organic Inputs** | Jeevamrut, Ghanjeevamrut, Beejamrut, Neemastra, Agniastra, Brahmastra, Dashparni — scaled to your area | No |
| **AI Assistant** | Chat in your language, voice input, read-aloud answers | Yes |

All screens switch instantly between **मराठी / हिंदी / English**.

---

## Quick start (5 minutes)

### 1. Install Rust (one time)
- **Windows:** download and run **rustup-init.exe** from <https://rustup.rs>. If it says the *Visual Studio C++ build tools* are missing, let it install them (tick **Desktop development with C++**). Then close and reopen PowerShell.
- **macOS / Linux:** `curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh`

Check it worked:

```bash
cargo --version
```

> Prefer Node.js? The old server is still included: install **Node.js 18 or newer** from <https://nodejs.org> and use `npm start` in step 4 instead. It has the same features.

### 2. Get your free Gemini API key
1. Go to **<https://aistudio.google.com/app/apikey>** and sign in with a Google account.
2. Click **Create API key** and copy it.

The Gemini API has a free tier — no credit card needed. It is rate-limited (a limited number of requests per minute and per day).

### 3. Add the key
In the project folder, copy `.env.example` to a new file named `.env`:

```bash
# macOS / Linux
cp .env.example .env

# Windows (PowerShell)
copy .env.example .env
```

Open `.env` in any text editor and paste your key:

```
GEMINI_API_KEY=paste-your-key-here
```

### 4. Run it

```bash
cargo run --release
```

The first time, it downloads the Rust libraries and builds the server (about 2–5 minutes). After that it starts in under a second. Open **<http://localhost:3000>** in Chrome. Done!

Old Node.js server: `npm start` (or `node server.js`).

The terminal shows which AI model was picked automatically (the newest free Gemini "Flash" model available to your key).

---

## Optional: free backup AI (Groq)

When Gemini's free limit is reached, Ankurit can automatically use a second provider for text answers (chat, guides, planner).

1. Get a free key at **<https://console.groq.com/keys>**
2. Add it to `.env`:

```
GROQ_API_KEY=your-groq-key
```

That is all — the default Groq models (`openai/gpt-oss-120b` for text, `qwen/qwen3.8-27b` for photos) are in `lib/ai-config.json`. Mistral (`MISTRAL_API_KEY`) and OpenRouter (`OPENROUTER_API_KEY` + `OPENROUTER_MODEL`) work the same way; for any other service use `OPENAI_API_KEY`, `OPENAI_BASE_URL` and `OPENAI_MODEL`.

Any **OpenAI-compatible** API works (OpenRouter, OpenAI, a local Ollama server, etc.) — just change the base URL and model. With `OPENAI_*`, photo scanning stays on Gemini unless you set `OPENAI_VISION=true` (or `OPENAI_VISION_MODEL`) with a model that can read images.

---

## Use it on your phone

**Same Wi-Fi (for testing):** find your computer's local IP (e.g. `192.168.1.5`) and open `http://192.168.1.5:3000` on your phone.
Note: browsers only allow the **microphone** on `https://` sites or `localhost`, so voice input works after you deploy (below).

**Install like an app:** once deployed with https, open the site in Chrome on Android → menu → **Add to Home screen**.

---

## Deploy online (free options)

The server is one small program plus the `public/` folder, so it runs on almost any host. Ready-made files are included:
`vercel.json` (Vercel), `render.yaml` (Render one-click Blueprint), `Dockerfile`, and `deploy/nginx-ankurit.conf` (VPS + HTTPS).

**Vercel:** see DEPLOY-VERCEL.md.

**Render.com (free web service)**
1. Push this folder to a GitHub repository (the `.gitignore` already keeps `.env` out).
2. On Render: **New → Blueprint →** pick the repo (uses `render.yaml`), or **New → Web Service** with runtime **Rust**,
   Build command `cargo build --release --bin ankurit`, Start command `./target/release/ankurit`.
3. Add environment variable `GEMINI_API_KEY` (and the optional ones).
4. Deploy — you get an `https://…onrender.com` address. (The first build takes a few minutes.)

**Railway, Fly.io, any VPS:** use the `Dockerfile` (it builds the Rust server), or build it yourself with `cargo build --release` and run `target/release/ankurit` from the project folder (it serves `public/` and reads `.env` there). The server reads `PORT` automatically.

> ⚠️ Never put your API key inside the `public/` files or commit `.env`. The key lives only on the server; the browser never sees it.

---

## Project structure

```
ankurit/
├── Cargo.toml           ← Rust server: name, libraries, build settings
├── build.rs             ← builds the list of your photos into the server (for Vercel)
├── src/                 ← the Rust server (same features as server.js)
│   ├── main.rs          ← run on your computer / server:  cargo run --release
│   ├── lib.rs           ← every /api/ address → its handler
│   ├── ai.rs            ← secure AI proxy (Gemini first, then Groq / Mistral / OpenRouter), streaming answers
│   ├── aiconf.rs        ← reads lib/ai-config.json, picks and orders the Gemini models
│   ├── news.rs, weather.rs, geo.rs, mandi.rs, schemes.rs, photos.rs
│   ├── input.rs, agri.rs, prices.rs ← pesticide & fertilizer check, online selling prices (safe page fetch)
│   └── config.rs, util.rs, net.rs, jsre.rs, statics.rs
├── api/
│   ├── rs.rs            ← Vercel function (Rust) — answers every /api/ address
│   └── node.js          ← Vercel fallback (the old Node.js server), off unless vercel.json points to it
├── server.js            ← the old Node.js server (still works: npm start)
├── lib/
│   ├── ai-config.json   ← AI settings for both servers: thinking level, length, temperature, wait time per task; model rules; backup defaults
│   ├── agri-data.json   ← banned / restricted pesticides, IRAC-FRAC-HRAC groups, govt fertilizer prices (update when the Government changes them)
│   ├── agri-inputs.js   ← Node.js code that reads agri-data.json
│   └── prices.js        ← Node.js online selling-price check
├── tests/               ← cargo test: Rust answers must equal the Node answers (golden.json)
├── tools/set-version.js ← sets a new version everywhere (run it whenever public/ changes)
├── rustfmt.toml         ← code formatting rules (cargo fmt)
├── package.json
├── .env.example         ← copy to .env and add your key
├── vercel.json          ← Vercel settings
├── render.yaml          ← Render Blueprint (one-click deploy)
├── Dockerfile           ← container image (Rust server)
├── deploy/nginx-ankurit.conf ← Nginx + HTTPS config for a VPS
└── public/              ← everything the browser loads
    ├── index.html
    ├── icon.svg, manifest.webmanifest
    ├── css/style.css    ← all styling
    └── js/
        ├── adapters.js  ← AI calls, read-aloud, voice input (browser side)
        ├── data.js      ← crops, pests, diseases, organic recipes, states, districts
        ├── i18n.js      ← every on-screen text in English / Hindi / Marathi
        └── app.js       ← screens and logic
```

## Customising

- **Add a crop:** add an entry to `CROPS` in `public/js/data.js` (copy an existing one). Pest and disease keys must exist in `PESTS` / `DISEASES`.
- **Add districts for another state:** add the state to `DISTRICTS` in `data.js` — the app then shows a dropdown instead of a text box.
- **Change any text / translation:** edit `public/js/i18n.js` (same key in `en`, `hi`, `mr`).
- **Change colours / fonts:** CSS variables at the top of `public/css/style.css`; the glass look (background, see-through cards, frosted bars) is the "v9.1 — premium glass" section at the end of the same file.
- **Change AI behaviour:** the shared expert persona is `EXPERT` / `sysPrompt()` in `app.js`; each feature's prompt is in `runGuide`, `runReco`, `runScan`, `runReview`, `chatRules`, `runSoilPlan`, `runSoilRead`, `runNewsAI`. Thinking level, temperature, length and wait time per task are in `lib/ai-config.json` (used by both servers). Structured answers get a JSON Schema made from the example in their prompt (`schemaFor` in `adapters.js`) — keep the "Reply with ONLY JSON: {…}" example up to date and the schema follows.
- **Add a foreign crop:** add it to `EXOTIC` in `data.js` with `x.good` / `x.ok` state lists and the money figures.
- **Change news sources:** set `NEWS_FEEDS` in `.env` (see `.env.example`), or edit `default_feeds` in `src/news.rs` (and `DEFAULT_FEEDS` in `server.js` for the Node server).

## Where data is stored

Crop records (My Crops) and saved soil reports are saved in the **browser on that device** (localStorage). Clearing browser data removes them, and they don't sync between devices. For accounts and cloud sync, add a database (for example Supabase or Firebase with phone-OTP login) — that's the natural next step for a public launch.

## Privacy note

On Google's **free** tier, requests may be used by Google to improve its products. Tell your users this, and avoid sending personal details in prompts. For production with real farmers, consider the paid tier, which has different data handling.

## Good to know

- AI answers can be wrong. The app tells farmers to confirm with their local **Krishi Vigyan Kendra** before spraying.
- Crop durations, stages and recipe amounts are general reference values; they vary by variety, region and weather.
- There are no live mandi prices or weather — the app links to official sites (Agmarknet, eNAM, Soil Health Card) instead of showing made-up numbers.
- **Kisan Call Centre: 1800-180-1551** (shown in the app).

## Check that AI works

After starting the server (`cargo run --release` or `npm start`), open **http://localhost:3000/api/ai-check** in your browser. You should see `"ok": true` and the model name. If it says `ok: false`, the `problem` line tells you why (usually a missing or wrong `GEMINI_API_KEY`).

## Deploy on Vercel

See **DEPLOY-VERCEL.md** — the project includes `vercel.json` and an `api/` folder so the AI, news, weather, location and photo services run as Vercel Functions (Mumbai region). Add your keys as Environment Variables in Vercel, push to GitHub, then open `/api/ai-check`.

## What's new in v6
- **पीक रक्षक (Crop Guardian)** — for every crop in My Crops it takes the hourly 7-day Open-Meteo forecast for your exact location and works out: hours of leaf wetness (RH ≥ 90% or dew-point gap ≤ 2 °C), humid-warm hours, rain, gusts, heat/cold and thunderstorm/hail codes. It then:
  - shows **weather alerts** (hail, heavy rain ≥ 64.5 mm/day and very heavy ≥ 115.6 mm/day as IMD defines them, gusts ≥ 50 km/h, heat ≥ 40 °C, cold ≤ 8 °C);
  - draws a **48-hour spray window** (daylight, no rain now or in the next 4 h, wind 3–15 km/h, ≤ 32 °C);
  - asks the AI for that crop's **disease/pest risks at its current stage**, quoting the weather numbers, with organic first and label-dose chemicals (once a day per crop, cached);
  - gives a **72-hour crop-insurance claim helper** (steps, call 14447, ready-made loss note to share).
- **Your own crop photo** — on any crop in My Crops tap "Add your photo" (camera or gallery). It is resized to 1600 px, kept on the phone (IndexedDB) and shown on My Crops, the crop page, tasks and Crop Guardian.
- **HD images** — news photos are requested at 1200 px (Agrowon/Quintype, The Hindu, Google News, WordPress), small RSS thumbnails are replaced with the article's og:image, crop photos are 1280 px with smaller standard sizes used for small icons.
- **बाजारभाव in detail** — each mandi is placed on the map by matching its town to the right district (Open-Meteo geocoding with state + district check; "≈" when only the district centre is known). Filter 25/50/100/200 km or all, sort by distance/price/latest, include neighbouring states, see every variety (min/max/modal), the real 7-day trend from the "Variety-wise daily market prices" dataset, change vs the previous report, and a district-wise summary. Correct data.gov.in filters are used (`state.keyword`, `commodity` for today; `State`, `Commodity`, `Arrival_Date` for history).
- **योजना (Schemes)** — the farmer fills a short form (land, ownership, category, gender, age, water, income, Farmer ID, KCC, crops, needed help). The server asks Gemini **with Google Search** to check today's official sources and returns eligible schemes with benefit/amount, why it fits, documents (tick-list), steps, where to apply, official link (only .gov.in/.nic.in kept), time, cost, deadline, helpline and the **sources it used**. If live search isn't allowed for the key, the list is clearly marked "not checked today". Saved to My reports with PDF.

## What's new in v5
- **News (full-photo reels):** one story per screen with the photo filling the screen, the headline and summary on it, and buttons on the right (सोपे / ऐका / शेअर / उघडा). The first tab, **🔥 मुख्य बातम्या**, shows the top headlines. The **अA** button changes the news language. The "simple words" answer opens in a sheet over the story; it stays there until the app is closed and is not saved in My reports. No bottom bar on News and on the full-screen chat.
- **बाजारभाव (Market prices):** daily mandi prices from Agmarknet (data.gov.in): nearest mandi first, the most common/min/max price, the change from the last report, a 7-day trend and nearby mandis by distance. It uses your current location by default (change it with **बदला**). Needs `DATA_GOV_API_KEY`.
- **अंकुर AI:** a round assistant button on the home page only. A greeting appears next to it, and tapping it opens the chat as a popup (⤢ for full screen).
- **My reports (⋮ → माझे अहवाल):** Crop Doctor, soil plans, crop guides, crop review, the planner and the weather plan are saved automatically, with a popup to open or rename. Chat answers have a "जतन करा" button. Each report can be opened, listened to, renamed, saved as PDF or deleted.
- **Upcoming farm tasks** are grouped crop by crop (plot, area, day, stage, progress).
- **Weather pill** is smaller, with no arrow; tapping it opens the Weather page.
- **Crop photos:** ⋮ → पिकांचे फोटो तपासा shows several real photos for each crop. Tap the right one. To show your choices to everyone, download `crop-photos.json`, put it in `public/img/` and push.
- **Fixes:** Listen → Stop now really stops. The AI is faster: no "thinking" delay for chat and quick answers, the fastest model goes first for quick answers, Groq goes first when it is set, and repeated questions are answered instantly from memory.

## What's new in v4.1

- **Several AI keys + free backups**: put 2–5 Gemini keys (`GEMINI_API_KEY=key1,key2` or `GEMINI_API_KEY_2…`). When a key's free limit is used up, the next key answers. If every Gemini key/model is busy, free backups take over in this order: **Groq → Mistral → OpenRouter → custom**. Groq and Mistral can also read crop photos. Check them all at **/api/ai-check** — it tests every key and backup separately.
- **Exact location with village name**: ⋮ → *Use my current location* uses the phone's GPS (most accurate fix within ~12 s) and finds your village/town, taluka, district and state with OpenStreetMap. Or search your village by name. Weather and AI answers then use your exact place.
  - On a phone, GPS works only on an **https** link (or `localhost`). If you open the app as `http://192.168.x.x:3000`, use the village search instead, or publish the app with https (Render, Railway, etc. give https automatically).
- **News "simple words"** now reads the **full article** (not only the headline) before explaining. The language button is now just a 🌐 icon.

## What's new in v4

- **News like Inshorts**: one story per screen — swipe up/down (arrow keys or mouse wheel on a computer). The **category bar** (सर्व, बाजार व भाव, हवामान, योजना…) with story counts is at the top; the 🌐 button picks the news language.
- **Download AI reports as PDF**: every AI result (crop guide, crop review, Crop Doctor, soil plan, home soil test, weather plan, planner, news explanation) has a **Download PDF** button. It opens a clean report page → tap “Save as PDF / Print”.
- **Smaller weather box** on the home screen (35% smaller).
- **Real crop photos** from Wikimedia Commons (field photos, drawings/maps skipped). To use your own photo, put it in `public/img/crops/<crop-id>.jpg`.

## When Google says "busy" (503)

Free Gemini models are sometimes overloaded. Ankurit now tries several free models in turn (gemini-flash-latest → gemini-2.5-flash → flash-lite …), skips a busy one for 2 minutes, and gives up on a model that does not start answering within 25 seconds (`AI_TIMEOUT_SEC`). For an extra safety net, add a free Groq key as `OPENAI_API_KEY` — it is used automatically if every Gemini model is busy (text answers only).

## What's new in v3

- **Crop Doctor**: Leaf Doctor and Insect ID merged — one photo finds disease, pest damage, nutrient deficiency or a friendly insect.
- **Weather**: current weather on the home screen (tap to expand), hourly + 7-day forecast, automatic farm advice (spraying, irrigation, heat/cold/heavy rain, fungal risk) and an AI weather plan. Data from Open-Meteo (free, no key).
- **⋮ Settings menu** (top right): location (state, district or GPS), language, weather, bigger text, helpline, useful links, clear data.
- **118 crops** with photos (from Wikipedia), including all main Maharashtra crops: leafy greens, gourds, fruits (mango, chiku, lime, grapes, orange…), flowers, fodder, betel leaf, etc. Foreign crops are now a filter inside the Crop Library.
- **Organic inputs**: Agniastra/Brahmastra renamed to *Chilli-Garlic Pest Spray* and *Five-Leaf Pest Spray*; added Panchagavya, Matka Khat, Sour Buttermilk spray, Neem Seed Kernel Extract (NSKE 5%), Fish Amino Acid and Egg-Lemon tonic.
- **AI fix**: a wrong or badly written `GEMINI_MODEL` (for example `models/gemini-2.5-flash` or with a comment) no longer breaks AI — it is cleaned up or replaced automatically.

## How the AI is tuned

- One **expert system instruction** (Indian agronomist, ICAR/SAU/KVK practices, organic first, CIB&RC-registered active ingredients only, no brand names, never invented numbers) is sent with every request, plus your location, date, season, your crops and your latest soil test.
- Answers are forced into your language, with doses **per 15-litre pump and per acre**.
- Per-task settings (`lib/ai-config.json`): newest Gemini models get a thinking level (photo diagnosis high, guides / JSON / web search medium, chat low; Lite models at most low); older 2.5 models get temperature (chat 0.4, guides 0.35, photo 0.15, JSON 0.2) and a thinking budget. Structured answers follow a JSON Schema taken from each prompt's example. Broken JSON is retried automatically; a busy Gemini is retried once before switching to the backup provider.
- Optional live Google Search for chat (current prices, schemes, weather): set `AI_WEB_SEARCH=true` in `.env`. Turns itself off if your model/key does not support it.

## Farm news

The server collects news every 15 minutes (`NEWS_REFRESH_MIN`) and keeps the last good copy if a source is down. Agrowon is read first through its public site API (with its RSS feed and Google News as fallbacks). Photos and summaries missing from a feed are filled from the article's page preview. The app only shows the headline, a short summary and a link — tapping "Read full news" opens the publisher's site.

## Troubleshooting

| Problem | Fix |
|---|---|
| News page empty | The server needs internet access to the news sites. Check the terminal for `news source … failed` lines. |
| "AI is not set up yet" | `.env` is missing or `GEMINI_API_KEY` is empty. Add it and **restart** the server. |
| "Too many requests" | Free-tier limit reached. Wait a minute, add the Groq backup, or lower usage. |
| "model not found" in terminal | Set `GEMINI_MODEL` in `.env` to a model listed in Google AI Studio. |
| "API key is not valid" | Re-copy the key from AI Studio; no spaces or quotes. |
| Mic button missing | Voice input needs Chrome/Edge and an `https://` site or `localhost`. |
| Read-aloud is in a Hindi voice for Marathi | Most devices have no Marathi voice; the Hindi voice reads Devanagari well. Android: Settings → Text-to-speech → install Marathi. |
| Port 3000 busy | Set `PORT=4000` in `.env`. |
| `cargo` not found | Install Rust (Quick start step 1), then close and reopen the terminal. |
| Windows: `link.exe not found` while building | Run the Visual Studio Installer and add **Desktop development with C++** (rustup offers this), then build again. |
| Changed a file in `public/` but the Rust server shows the old one | `public/` is read from disk on every request — reload the page (the phone's offline copy updates in the background). Only `src/`, `lib/agri-data.json` and `Cargo.toml` need `cargo run --release` again. |

---

Built with plain HTML, CSS and JavaScript + a zero-dependency Node.js server.
