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
