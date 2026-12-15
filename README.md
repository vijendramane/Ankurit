<div align="center">

<img src="public/icon.svg" width="96" alt="Ankurit logo">

# Ankurit · अंकुरित

### तुमचा AI शेती सोबती — your AI farming companion

**From sowing to selling, in Marathi, Hindi and English. Free, fast, and it works even without internet.**

<a href="https://YOUR-APP-LINK"><img src="https://img.shields.io/badge/Open_the_app-1D6F42?style=for-the-badge&logo=googlechrome&logoColor=white" alt="Open the app"></a>

![Rust](https://img.shields.io/badge/Server-Rust-B7410E?logo=rust&logoColor=white)
![PWA](https://img.shields.io/badge/Installable-PWA-5A0FC8?logo=pwa&logoColor=white)
![Offline](https://img.shields.io/badge/Works-offline-2F8F57)
![Gemini](https://img.shields.io/badge/AI-Google_Gemini-4285F4?logo=googlegemini&logoColor=white)
![Languages](https://img.shields.io/badge/मराठी_·_हिंदी_·_English-E9B949)
![Licence](https://img.shields.io/badge/Licence-All_rights_reserved-555555)

</div>

---

*Ankurit* means **"sprouted"**: the moment a seed comes alive. It puts an agriculture expert, a crop doctor, the mandi rates and the weather into one simple app that runs in the phone's browser. There's nothing to download from a store and no account to create.

## 🌱 Why farmers like it

- **Speaks your language.** Every screen, answer and voice reply is in मराठी, हिंदी or English, and you can switch with one tap.
- **Made for village networks.** It stays light on slow 2G/3G connections, and once opened, your crops, notes and saved reports work without internet.
- **Advice you can act on.** Doses are given per acre and per 15-litre pump, with organic options first, safety tips, and the waiting period before harvest.
- **Private by default.** Your farm records stay on your own phone.

## ✨ What you can do

| | Feature | What it does for you |
|---|---|---|
| 🤖 | **Ask Ankurit AI** | Ask any farming question by typing or speaking, and hear the answer read aloud. It sticks to farming: crops, soil, water, pests, livestock, markets and schemes. |
| 📷 | **Crop Doctor** | Take a photo of a sick leaf or an insect to get the likely disease or pest, how sure the AI is, how serious it is, and what to do. Organic treatments come first. |
| 🧪 | **Pesticide & fertilizer check** | Type a product name or photograph its label. Ankurit tells you whether it's **banned or restricted**, how to use it safely and correctly, and what it costs at online shops. |
| 🛡️ | **Crop Guardian** | Warns you before the weather brings disease or pests to *your* crops, for example "humid for the next 2 days, check your tomatoes for blight". |
| ☀️ | **Weather** | The forecast for your village and the best time to spray. |
| 💰 | **Mandi prices** | Today's market rates from government (Agmarknet) data, for your market and the ones nearby. |
| 📚 | **Crop library** | 118 crops with season, sowing months, soil, water, growth stages, pests and an organic care plan, plus high-value crops for your area. |
| 🌾 | **My Crops** | Track each field: crop stage, tasks, expenses, sales, profit per acre and a farm diary. |
| 🧫 | **Soil test** | Enter or photograph your Soil Health Card to get a colour-coded rating and a fertilizer plan in bags for your crop and area. |
| 🏛️ | **Government schemes** | Find the farmer schemes that fit you, with what you get and how to apply. |
| 🐄 | **Organic inputs** | Jeevamrut, Beejamrut, Dashparni, Neemastra and more, with quantities scaled to your land. |
| 📰 | **Farm news** | Fresh news from Agrowon and other farm sources. Listen to it, or have it explained in simple words. |

## 📲 Start in one minute

1. **Open the app:** 👉 **https://YOUR-APP-LINK**
2. **Pick your language:** मराठी, हिंदी or English.
3. **Allow your location** (or choose your district), so weather, mandi rates and advice match your area.
4. **Tap a tile** on the home screen, or the green 🌱 button to talk to Ankurit AI.

**Install it like an app** (works offline and opens full screen):
- **Android (Chrome):** menu ⋮ → *Install app* / *Add to Home screen*
- **iPhone (Safari):** Share □↑ → *Add to Home Screen*
- **Computer (Chrome / Edge):** click the install icon in the address bar

**Handy tips:**
- 🎤 Tap the mic to speak instead of typing.
- 🔠 ⋮ Settings → *Bigger text* makes everything easier to read.
- ✨ ⋮ Settings → *Glass look* switches between the premium look and a simple look for older phones.
- 📶 No signal? Your crops, diary, reports and crop guides still open.

## 🛠️ Tech stack

| Layer | Built with |
|---|---|
| **Server** | **Rust**, using [axum](https://github.com/tokio-rs/axum) (web server), [tokio](https://tokio.rs) (handles many farmers at once), [reqwest](https://github.com/seanmonstar/reqwest) (calls to outside services) and [serde](https://serde.rs) (JSON). It's a single fast program: starts in about 11 ms and uses about 12 MB of memory. |
| **Hosting** | [Vercel](https://vercel.com) running the Rust server as a serverless function (Mumbai region). A matching **Node.js** server is kept as a backup. |
| **App** | An installable **Progressive Web App** in plain HTML, CSS and JavaScript, with no heavy framework, so it stays light on cheap phones. A **Service Worker** keeps it working offline. |
| **Design** | A glass-style interface, a sprout opening animation and gentle motion, all in pure CSS. A calm version is used automatically on phones set to reduce motion. |
| **AI** | **Google Gemini** (newest Flash models, chosen automatically). Answers that fill screens come back in a fixed structured format (JSON schema), and Google Search grounding is used for current scheme and price information. If Gemini is busy, **Groq**, **Mistral** or **OpenRouter** answer instead. A server-side rule keeps the assistant on farming topics. |
| **Data** | Mandi prices from [data.gov.in / Agmarknet](https://www.data.gov.in), weather from [Open-Meteo](https://open-meteo.com), news from Agrowon and other farm news feeds, crop photos from Wikimedia Commons, and the Government of India's banned and restricted pesticide lists. |
| **Quality** | `cargo test` and `clippy`, Playwright browser tests covering every screen in 3 languages, offline and slow-network tests, and random-tap tests. Results are in [TEST-REPORT.md](TEST-REPORT.md). |

## 🔒 Privacy & safety

- **Your records stay with you.** Crops, expenses, diary and soil reports are saved **only on your phone**.
- **Only what you ask is sent.** Photos and questions go to the AI service only when you ask, and your API keys never reach the phone.
- **Ankurit gives guidance, not guarantees.** Always follow the product label, and for serious problems contact your local **Krishi Vigyan Kendra (KVK)** or the **Kisan Call Centre: 1800-180-1551** (toll-free).

## 💬 Feedback

Found a wrong answer, or have an idea that would help farmers? [Open an issue](https://github.com/vijendramane/Ankurit/issues). Every suggestion is read.

## 📜 Licence

© 2026 Vijendra Mane. **All rights reserved.**

Ankurit is free for farmers to **use** as an app. Its code, design, and content may not be copied, changed, hosted, or reused without written permission. See [LICENSE](LICENSE) for the full terms.

<div align="center">

**Made with care for Indian farmers by [Vijendra Mane](https://github.com/vijendramane)** 🌾

*If Ankurit helped you, give it a ⭐ so more farmers can find it.*

</div>
