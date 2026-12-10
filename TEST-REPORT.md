# Ankurit v9.2 — test report (opening screen and motion)

Everything from v9.1 was run again on the final v9.2 code, plus a new motion test.

| Area | Result |
|---|---|
| Rust tests (`cargo test`), prices, answer schemas | 17 / 17, 79 / 79, 47 / 47 |
| Server API, AI settings, limits — Rust and Node | 41 / 41, 16 / 16, 5 / 5 on each |
| Vercel function binary | 34 / 34 |
| Whole app in the browser: pesticide check, user journeys, all 76 screens × 3 languages, typed text kept, XSS, offline, updates (8.1.3 → 9.2.0 → 9.2.1 → 9.2.2), reload-loop guard | all pass |
| **New — motion** (20 checks): opening screen in the saved language, never blocks taps, leaves soon after the app is ready, quick version on the second open of the day; a tapped section opens as a bubble and ends fully open; going back does not bubble; the language sweep runs, words change under the band, the band is removed, a quick double tap is safe; reduce-motion phones get a short opening screen, no bubble and no band; the simple look has no bubble | 20 / 20 |
| Random taps in 3 languages | 587 taps, 0 page errors, no sideways overflow |

**Found and fixed while testing:** with the sweep, the language used to be saved only when the words changed (a third of a second later), so closing the app right after tapping a language could lose the choice. It is now saved the moment it is tapped. Two browser tests that checked the words instantly after a tap now wait for the sweep.

**Smoothness** (phone screen, CPU 4× slower, glass look): opening Crop Doctor, the pesticide check and weather as a bubble — about 60 frames per second, 0 slow frames (median 16.7 ms, 95% within 17.4–18.6 ms). Language sweep — 2 slow frames, at the moment the whole screen redraws in the new language, hidden under the band.

**Speed of opening** (slow 4G / rural 3G, CPU 4× slower; app ready, measured without the opening screen): first visit 1,648 / 5,414 ms, opening again 470–586 / 442–536 ms, no internet 544 / 489 ms — the same as v9.1 within run-to-run noise. The opening screen adds about 5 KB to the first download. On a real phone the opening screen stays until the sprout has played (1.3 s first open of the day, 0.75 s later), so a cached open shows the home screen about 0.3–0.8 s later than in v9.1 — the price of the animation, chosen on purpose.

# Ankurit v9.1 — test report (AI settings for new models, exact answers, glass look)

All tests ran on the final code against simulated outside services (Gemini incl. Google Search grounding, Groq-style backups,
weather, news, maps, government data, test online shops). The simulated Gemini can be made **strict**: it refuses exactly what
the real newest models refuse (sampling settings or a thinking budget on Gemini 3, a thinking level on 2.5, a request ending with
an AI turn). Live Gemini / Groq could not be reached from the test machine — please open the site once after deploying
(DEPLOY-VERCEL.md, "v9.1 — update steps").

| Area | What was tested | Result |
|---|---|---|
| Rust unit + golden tests (`cargo test`) | New: settings per model family (Gemini 3 → thinking level, no sampling; Lite capped; 2.5 → temperature + budget; retry without thinking; unknown task), conversation always ends with the farmer, model ordering from a key's list, bundled AI config valid. Plus the v9.0 golden tests (Rust = Node answers) | 17 / 17 |
| AI settings, both servers (`ai_params`) | Newest models in strict mode: chat (thinking "low"), photo diagnosis ("high"), JSON Schema sent, a refused schema retried as plain JSON, never ends with an AI turn, bad schema refused; only a 2.5 key: temperature + budget; Gemini down → backups: reasoning model gets no sampling settings, normal model gets sampling + JSON mode, a retired model is skipped, **a retired saved model switches to the current default and keeps answering** | 16 / 16 Rust, 16 / 16 Node |
| Answer shapes (`schemas`) | All 8 "Reply with ONLY JSON" prompts in the app give a valid JSON Schema (every key required, fixed choices as enums, numbers / null / lists right), no schema for prompts without an example | 47 / 47 |
| Settings instead of fixed numbers (`limits`) | `LIMIT_GEO=2/4`: per phone and per address; a broken value keeps the default; defaults without settings | 5 / 5 Rust, 5 / 5 Node |
| Server API | All endpoints as in v9.0 (version checks now read the version from `sw.js`) | 41 / 41 Rust, 41 / 41 Node |
| Vercel | Config + the real Vercel function binary | 34 / 34 |
| Whole app in the browser (Rust server) | Pesticide check screens, user journeys, all 76 screens in 3 languages, **typed text kept on re-draws** (new), XSS, offline use, app updates (8.1.3 → 9.1.0 → 9.1.1 → 9.1.2), reload-loop guard | all pass |
| Random taps | Long random-tap test in 3 languages (glass look) | 534 taps, 0 page errors, no sideways overflow |
| Readability of the glass look | Small grey text measured against the real see-through cards on 10 screens | all ≥ 4.5 : 1 (the one lower reading was the coloured dot next to "saved on this device", not text) |
| Glass look switch | Settings → Glass look off → simple look at once, remembered after reopening; switched on again → glass back | pass |

**Found and fixed while testing:** the offline test failed now and then. The cause was a real bug, not the test: when weather,
photos or AI status arrived while the farmer was typing (common on slow networks), the screen re-drew and **wiped what was typed**
(product name / area in the pesticide check, the Crop Doctor note, the scheme form). The re-draw now keeps every field the farmer
changed, unless the app itself changed that field. The new `keep_typed` test fails on v9.0 and passes on v9.1; the same steps as the offline test
passed 6 / 6 times afterwards (2 / 6 before).

**Speed on a phone** (same machine, same day, network slowed down, CPU 4× slower; v9.0 measured again for a fair comparison):

| | v9.0 | v9.1 (glass) |
|---|---|---|
| Slow 4G — first visit (ready) | 1,683 ms | 1,712 ms |
| Slow 4G — open again | 606 / 449 ms | 548 / 458 ms |
| Slow 4G — no internet | 411 ms | 433 ms |
| Rural 3G — first visit | 5,322 ms | 5,320 ms |
| Rural 3G — open again | 498 / 499 ms | 461 / 531 ms |
| Rural 3G — no internet | 486 ms | 365 ms |
| Data for the first visit (incl. offline copy) | 257 KB | 260 KB |

The glass look adds about 3 KB and no measurable time; differences above are run-to-run noise.

**Scrolling smoothness** (phone screen, CPU 4× slower, 3 s of scrolling under the frosted bars):

| | home | crops | weather |
|---|---|---|---|
| Glass look — median frame / 95% within | 16.4 / 21.2 ms | 16.6 / 18.8 ms | 16.6 / 20.0 ms |
| Simple look — median frame / 95% within | 16.7 / 17.6 ms | 16.7 / 19.5 ms | 16.7 / 17.6 ms |

Both stay at about 60 frames per second with no frame over 34 ms. (Measured in a desktop browser with a slowed CPU; very old
phones with weak graphics may still prefer the simple look — it switches on by itself on phones with under 2 GB memory or when the
phone asks for less transparency.)

**Code checks:** `cargo fmt --check` clean, `cargo clippy --all-targets` no warnings, no secrets in any tracked file.

# Ankurit v9.0 — test report (server rewritten in Rust)

All tests ran on the final code against simulated outside services (Gemini incl. Google Search grounding, weather, news, maps,
government data and test online shops), so every success and failure case could be forced on purpose. Live services could not be
reached from the test machine — please open the site once after deploying (DEPLOY-VERCEL.md, "Check after the deploy").

| Area | What was tested | Result |
|---|---|---|
| Same answers as Node (`cargo test`) | 157 pesticide / fertilizer cases (active ingredients + strength, IRAC/FRAC/HRAC group, banned / restricted / crop bans in 3 languages, government price, "is it a fertilizer"), 34 pack sizes, brand words, 10 search targets, 19 product matches, 19 shop pages of every type (JSON-LD, price specs, MRP-as-price, non-INR, product groups, aggregate offers, meta tags, microdata, Next.js data, page text), "price shown next to ₹ and not as MRP", private-address and URL rules, AI price lists — compared with the Node answers | all identical |
| Rust unit tests | JavaScript-style patterns (ASCII \d \w \b, look-ahead / look-behind), pack sizes, Indian number grouping, private addresses, price on page; every pattern in the source compiles | 10 / 10 |
| Server API (Rust) | All endpoints incl. AI streaming, wrong JSON, other-website block, schemes + scheme news, pesticide check (info, banned, crop ban in Hindi, DAP / urea government price), online prices (verified selling prices only; MRP-only, wrong product, private-address and 15-s slow shops dropped), news + full article (private address refused), crop photos, mandi, weather, location | 41 / 41 |
| Server API (Node fallback) | Same 41 tests against `server.js` | 41 / 41 |
| Vercel | Config (2 functions, catch-all rewrite to `api/rs`, 120 s, region, Cargo targets, `target/` not committed, one agri data file); the **real Vercel function binary** started like `vercel dev`, in an empty folder (no `public/`), answering both URL forms (`/api/news` and `/api/rs?__path=news`), streaming AI answers, schemes, prices, photo library from the built-in list, ai-check closed online, no keys in the log; Node fallback function in both URL forms | 34 / 34 |
| Whole app in the browser (Rust server) | Pesticide check screens, user journeys, all 76 screens in 3 languages, XSS, offline use, app updates (8.1.3 → 8.2.0 → 8.2.1 → 8.2.2), reload-loop guard | all pass |
| Random taps | Long random-tap test in 3 languages on the Rust server | 535 taps, 0 page errors, no sideways overflow |

**Speed and memory** (same 2-core test machine, the load generator shares the CPU, so numbers are for comparison only):

| | Node server.js | Rust server |
|---|---|---|
| Start (program start → first answer) | 67 ms | 11 ms |
| Memory when idle | 53 MB | 12 MB |
| Memory after the load below | 139 MB | 58 MB |
| `/api/status` | 8,800 answers/s, 95% within 9.4 ms | 20,000 answers/s, 95% within 3.8 ms |
| `/api/cropimgs` | 11,800 /s, 5.8 ms | 26,500 /s, 2.5 ms |
| `/api/news` | 19,900 /s, 2.6 ms | 34,100 /s, 1.9 ms |
| `app.js` (brotli) | 3,100 /s, 18 ms | 9,000 /s, 4.9 ms |

What this means for farmers: answers that wait for Gemini, shops or news sites take as long as before (those services set the
time). The phone app itself was already opening from the phone's own copy. The gains are on the server: faster cold starts on
Vercel, much less memory, and room for many more farmers at the same time.

**Fixed while testing:** the app-update test was sometimes failing for both servers because Chrome looks for a new `sw.js` shortly
after a page loads — the test now waits for that before publishing the next version (app behaviour unchanged). The Rust static-file
server keeps files in memory (re-read only when changed) and compresses each file once, one at a time.

# Ankurit v8.2 — test report (pesticide & fertilizer check, faster opening, whole app)

All tests ran on the final code against simulated outside services (Gemini incl. Google Search grounding and label reading,
weather, news, maps, government data, and test online shops of every page type), so every success and failure case could be
forced on purpose. **Real shop prices could not be checked from the test machine (no internet there) — please open the two
links in DEPLOY-VERCEL.md once after deploying.**

| Area | What was tested | Result |
|---|---|---|
| Price reading (unit) | Pack sizes (150 ml, 1 ltr, 30 ml × 5, pack of 8, 45 kg …), schema.org JSON-LD (incl. MRP in a ListPrice spec and MRP wrongly put as price), meta sale-price tags, microdata, Next.js shop data, MRP-only page, MRP number never taken as selling price, Indian number formats, related products on a page, brand vs same-technical vs other-strength vs combination products, urea vs urea phosphate, NPK grades, safe-fetch address rules | **79/79** |
| Server (API) | All 12 endpoints + `/api/input` (info, prices, banned, crop bans in Hindi, DAP/urea government price, cross-site blocked, Vercel rewrite path), errors, path tricks, `.env` not served, security headers, 304 for unchanged files | **41/41** |
| Online prices end to end | 7 test shops: Shopify variants, JSON-LD, microdata, MRP-only, wrong product, a shop that redirects to a private address, a 15-second slow shop | verified prices only; MRP-only / wrong / private / slow all dropped; selling price < MRP everywhere |
| Vercel | 12 functions, each only loads server.js; `/api/input` rewrite to `api/schemes.js` works whether Vercel passes the original or the rewritten URL; `lib/` traced; 120 s | **23/23** |
| Checker screens | Name + crop + area, progress steps, result, dose for crop, days before harvest, group + rotation, prices with best value, same-technical cheaper brand, cost for the farmer's area, own-shop price, PDF report, language switch + "get it in this language", banned product, urea government price (exact ₹266.50), label photo (reg. no., expiry, printed MRP), expired banned old stock, registration number for a different chemical (fake warning sign), blurry photo, history, Crop Doctor → checker | **34/34** |
| Journeys (whole app) | New crop cycle → AI timetable → tick task → expense → Crop Doctor → save to diary → chat → weather → schemes → news reels → reports → soil, organic, Crop Guardian, planner, photos → language remembered after restart → checker from menu | **19/19** |
| Every screen | 19 screens × Marathi/Hindi/English on a phone + English desktop, with saved data: page errors, sideways scrolling, untranslated text | **76 screens, 0 problems** |
| Bad days | AI down (chat, checker by brand, checker by technical), every outside service down, phone offline after first use (app opens, banner, saved checks open with prices, new check says no internet) | **22/22**; no technical words shown |
| Safety | Malicious text from AI and from a shop page (scripts, `onerror`, `javascript:` links) in the checker and its PDF | nothing runs, shown as plain text |
| Updates | 8.1.3 → 8.2.0 (new version at once, no needless reload, old copy removed); 8.2.0 → 8.2.1 untouched (switches by itself); while busy (message, no reload, next open new); broken deploy (never a reload loop) | **9/9 + loop guard**, repeated 4× |
| Random taps | Every visible button / link / list on 16 screens, Marathi, Hindi, English | **534 taps, 0 errors**, no sideways scrolling |

**Speed** (same test for both versions; phone CPU slowed 4×; slow 4G = 150 ms / 1.6 Mbps, rural 3G = 400 ms / 400 kbps):

| | v8.1.3 | v8.2.0 |
|---|---|---|
| Open again — slow 4G | 1.46–1.60 s | **0.58–0.62 s** |
| Open again — rural 3G | 4.91–4.97 s | **0.49–0.53 s** |
| Open with no internet | 0.42–0.43 s | 0.48–0.56 s |
| First visit — slow 4G / rural 3G | 1.43 s / 4.87 s | 1.66 s / 5.34 s (the new screen adds code) |
| First visit, total data incl. offline copy | 421 KB | **257 KB** |
| Full screen redraws when opening | 3 first time / 2 after | 2 / 1 |

Found and fixed while testing: offline banner and a long saved-check name could make the page wider than the phone; the history
row arrow had no size; "best value" badge never showed; urea price was rounded; a second "download" button that did nothing;
blurry-photo message hid the form; Docker image missed `lib/`; a missed "new version" signal when the update finished while the
page was still loading.

---

# Ankurit v8.1.1 — news photo fills the top half, news text in the bottom half (all news tests re-run: pass)

# Ankurit v8.1 — test report (news & crop photos)

| Check | Result |
|---|---|
| News photo test: 6 photo kinds (big, small, portrait, square, tiny-only, broken) × 6 screens (320–1366 px, 1×–3× screens) | **all pass**: never stretched (circle stays round), whole photo visible, never enlarged past its own size, never under the headline or side buttons |
| Small feed photo | swapped automatically for the article's own big photo (300 px → 1400 px) |
| Broken photo | replaced by the article's big photo; if none, the coloured card |
| Article lookup down (bad network) | small photo shown at real size (no blur), broken → coloured card, no errors |
| Home news cards + full-article reader, 3 screens | **all pass**: portrait/square photos shown whole on a blurred copy instead of zoomed |
| Crop photo picker (mock Commons with food, seeds, market, portrait, tiny, drawing) | always picks the sharp wide field photo; prefers Commons "Quality images" |
| `tools/get-crop-photos.js` | downloads, skips your own photos, `--dry`, `--all`, named crops, unknown names, network down: all behave |
| Monkey test: every button on 16 screens × mr/hi/en | **825 taps, 0 problems** |
| Journeys mr/hi/en, audit (18 screens × 3 langs + API down), chaos, loops, offline, offline2, newsfit (7 sizes), keyboard, AI-down, smoke, f77, ui, devices | **all pass** |
| Vercel simulation (12 functions, cold start article + photo) | **all pass** |

Note: the photo downloader must run on your own computer (it needs internet access to Wikimedia).

---

# Ankurit v8.0 — production test report

All tests run on the final code with simulated outside services (AI, weather, news, maps, government data),
so every success and failure case could be forced on purpose. Real-service behaviour should be spot-checked once after deploy.

| Area | What was tested | Result |
|---|---|---|
| Monkey test | Every button on 16 screens tapped one by one, in Marathi, Hindi, English (825 taps) | 0 crashes, 0 errors |
| User journeys | New farmer from install screen → location → add crop → AI review → AI schedule (tick, note) → diary, expense, income → photo crop doctor → chat (short + detailed) → news reader → schemes → organic, weather, soil, Crop Guardian, library, planner, reports → language switch → delete crop. 28 steps × 3 languages | 84/84 passed |
| AI not configured | Same journey on a server with no AI key | Friendly "Ankur AI is resting" messages, 0 problems |
| Services down | Weather, news, maps, data down (AI on); then everything down incl. AI | 0 problems; no endless spinners; no technical words |
| Offline | Open app with no internet (crops, weather, news from phone), AI says "no internet", back online → AI works without reload; status check failing at start | Passed |
| No request loops | Every screen with services failing, and with AI down | Max 1 retry per service, then a clear message |
| Corrupted saved data | 7 kinds of broken phone storage | App repairs data at start, no blank screens |
| Phone storage full | Caches cleared + save retried; truly full → farmer told clearly | Passed |
| Screen sizes | 320 px phone, iPhone SE, Android phones, iPad portrait/landscape, laptop, 1920 px; installed desktop window; news on 7 sizes | No overflow, news never cut |
| Slow networks | Slow 3G / fast 3G / weak 4G | First visit 4.9 s / 1.6 s / 0.9 s, next visits 0.2 s |
| Font server blocked | Google Fonts hanging | App visible in 0.4 s (was 20.5 s) |
| Keyboard & screen reader basics | 42 tab stops all with visible focus; menu traps focus, Esc closes, focus returns | Passed |
| Rate limits | 34 rapid AI questions from one phone | Friendly "please wait a minute"; another phone on the same IP still works |
| Server load | 2,000 farmers (own IP + phone id each), all endpoints mixed, 300 at a time, 6 rounds = 96,000 requests | 0 failures, ~1,700–3,000 req/s, memory levels off (no leak) |
| Heavy farmer on slow phone | 30 crops × 400 diary × 250 expenses × 45 tasks + 300 reports (≈5 MB) | Screens 20–160 ms; long lists paged |
| Security | Other-website requests blocked, oversized/odd input rejected, javascript: links blocked, AI text rendered safely, owner check private, security headers, no key in any response | Passed |
| Vercel | All 12 functions run as Vercel functions | Passed |
