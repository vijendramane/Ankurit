//! FARM NEWS — Agrowon first, plus other trusted farm news sources. Sources can be changed with NEWS_FEEDS (JSON array).

use crate::app;
use crate::net;
use crate::util::{self, clip, decode_ent, js_slice, now_ms, strip_html};
use axum::body::Body;
use axum::http::Response;
use futures_util::future::{BoxFuture, FutureExt, Shared};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, LazyLock, Mutex};

const UA: &str = "Mozilla/5.0 (compatible; AnkuritNews/2.0; +https://github.com/)";
const ACCEPT: &str = "application/rss+xml, application/xml, application/json, text/html;q=0.9, */*;q=0.5";
const ACCEPT_LANG: &str = "mr-IN,hi-IN;q=0.9,en-IN;q=0.8";

#[derive(Clone, Debug, serde::Deserialize, Default)]
pub struct Feed {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub lang: String,
    #[serde(default, rename = "type")]
    pub kind: String,
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub base: String,
    #[serde(default)]
    pub max: Option<f64>,
    #[serde(default, rename = "onlyIfEmpty")]
    pub only_if_empty: String,
}

fn gnews(q: &str, lang: &str) -> String {
    let (hl, ceid) = match lang {
        "mr" => ("mr", "IN:mr"),
        "hi" => ("hi", "IN:hi"),
        _ => ("en-IN", "IN:en"),
    };
    format!("https://news.google.com/rss/search?q={}&hl={}&gl=IN&ceid={}", util::enc_component(&format!("{} when:7d", q)), hl, ceid)
}
#[allow(clippy::too_many_arguments)] // one row of the feed table below
fn feed(id: &str, name: &str, lang: &str, kind: &str, url: String, base: &str, max: f64, only: &str) -> Feed {
    Feed {
        id: id.into(),
        name: name.into(),
        lang: lang.into(),
        kind: kind.into(),
        url,
        base: base.into(),
        max: Some(max),
        only_if_empty: only.into(),
    }
}
fn default_feeds() -> Vec<Feed> {
    vec![
        feed("agrowon", "Agrowon", "mr", "quintype", String::new(), "https://agrowon.esakal.com", 80.0, ""),
        feed("agrowon-gn", "Agrowon", "mr", "rss", gnews("site:agrowon.esakal.com", "mr"), "", 60.0, "agrowon"),
        feed("thehindu", "The Hindu", "en", "rss", "https://www.thehindu.com/sci-tech/agriculture/feeder/default.rss".into(), "", 15.0, ""),
        feed("kj-hi", "Krishi Jagran", "hi", "rss", gnews("site:hindi.krishijagran.com", "hi"), "", 15.0, ""),
        feed("kj-en", "Krishi Jagran", "en", "rss", gnews("site:krishijagran.com", "en"), "", 12.0, ""),
        feed("gn-mr", "Marathi news", "mr", "rss", gnews("शेतकरी OR शेती OR पीक OR बाजारभाव", "mr"), "", 20.0, ""),
        feed("gn-hi", "Hindi news", "hi", "rss", gnews("किसान OR खेती OR फसल OR मंडी", "hi"), "", 15.0, ""),
        feed("gn-en", "India news", "en", "rss", gnews("farmers OR agriculture OR crop India", "en"), "", 12.0, ""),
    ]
}
pub fn feeds_from_env(v: &str) -> Vec<Feed> {
    if v.trim().is_empty() {
        return default_feeds();
    }
    match serde_json::from_str::<Vec<Feed>>(v) {
        Ok(f) if !f.is_empty() => f,
        _ => {
            eprintln!("[ankurit] NEWS_FEEDS is not valid JSON — using defaults.");
            default_feeds()
        }
    }
}
fn max_or(f: &Feed, d: usize) -> usize {
    f.max.filter(|m| *m > 0.0).map(|m| m as usize).unwrap_or(d)
}

/* ---------- category detection — section names first, then words in Marathi, Hindi and English ---------- */
fn section_cat(s: &str) -> Option<&'static str> {
    Some(match s {
        "market-intelligence" | "marketintelligence" | "agriculture-price" | "bajarbhav" => "market",
        "weather-news" | "weather" | "hawaman" => "weather",
        "animal-care" | "pashudhan" | "dairy" => "livestock",
        "techno-wan" | "technowan" | "technology" => "tech",
        "yashogatha" | "success-story" => "success",
        "yojana" | "schemes" | "government-schemes" => "schemes",
        _ => return None,
    })
}
static CAT_WORDS: LazyLock<Vec<(&'static str, regex::Regex)>> = LazyLock::new(|| {
    vec![
        (
            "weather",
            util::re(
                r"(?i)हवामान|पाऊस|पावसा|मान्सून|मॉन्सून|गारपीट|अवकाळी|थंडीची|थंडी |उष्णतेची|चक्रीवादळ|मौसम|बारिश|वर्षा |ओलावृष्टि|आंधी|ठंड |शीतलहर|लू का|(?-u:\b)(weather|rain|rainfall|monsoon|cyclone|heatwave|heat wave|cold wave|imd|hailstorm|drought)(?-u:\b)",
            ),
        ),
        (
            "market",
            util::re(
                r"(?i)बाजारभाव|भावात|भाववाढ|भावाने|बाजार समिती|बाजारात|दरात|दर |आवक|मंडी|हमीभाव|निर्यात|आयात|खरेदी केंद्र|कीमत|दाम|भाव में|(?-u:\b)(msp|mandi|prices?|exports?|imports?|procurement|market)(?-u:\b)",
            ),
        ),
        (
            "schemes",
            util::re(
                r"(?i)योजना|अनुदान|सरकार|शासन|मंत्री|कर्जमाफी|कर्ज|पीकविमा|पीक विमा|भरपाई|पीएम किसान|पीएम-किसान|नमो शेतकरी|सब्सिडी|सरकारी|बीमा|किस्त|मुआवजा|(?-u:\b)(scheme|subsidy|yojana|insurance|pm-kisan|pm kisan|loan|compensation|minister|government|budget|policy)(?-u:\b)",
            ),
        ),
        (
            "livestock",
            util::re(
                r"(?i)पशु|जनावर|दूध|दुग्ध|गाई|गायी|म्हैस|शेळी|कोंबडी|कुक्कुट|पोल्ट्री|मत्स्य|डेअरी|डेयरी|लम्पी|पशुपालन|भैंस|बकरी|मछली|(?-u:\b)(dairy|milk|cattle|goats?|poultry|fisheries|fish farming|livestock|veterinary)(?-u:\b)",
            ),
        ),
        (
            "tech",
            util::re(
                r"(?i)तंत्रज्ञान|ड्रोन|यंत्रसामग्री|कृषी यंत्र|यांत्रिकीकरण|ट्रॅक्टर|ॲप|डिजिटल|सौर पंप|सौरऊर्जा|तकनीक|मशीन|ट्रैक्टर|(?-u:\b)(drones?|technology|tractors?|machinery|digital|app|artificial intelligence|ai|solar|startups?|agritech)(?-u:\b)",
            ),
        ),
        ("success", util::re(r"(?i)यशोगाथा|यशस्वी|प्रयोगशील|लाखांचे उत्पन्न|लाखों की कमाई|सफलता|सफल किसान|(?-u:\b)(success story|inspiring|earns)(?-u:\b)")),
        (
            "advisory",
            util::re(
                r"(?i)कीड|अळी|नियंत्रण|रोग|की खेती|शेती कशी|फवारणी|खते|खताचे|खत व्यवस्थापन|लागवड|व्यवस्थापन|बियाणे|सिंचन|पेरणी|काढणी|कीट|छिड़काव|खाद|बुवाई|बीज|सिंचाई|किस्म|(?-u:\b)(pests?|diseases?|fertili[sz]ers?|sowing|seeds?|variet(y|ies)|irrigation|harvest|advisory|organic)(?-u:\b)",
            ),
        ),
    ]
});
fn classify(title: &str, summary: &str, sections: &[String]) -> &'static str {
    for s in sections {
        if let Some(k) = section_cat(&s.to_lowercase()) {
            return k;
        }
    }
    let txt = format!("{} {}", title, summary);
    for (c, r) in CAT_WORDS.iter() {
        if r.is_match(title) {
            return c;
        }
    }
    for (c, r) in CAT_WORDS.iter() {
        if r.is_match(&txt) {
            return c;
        }
    }
    "other"
}
static FARM_RE: LazyLock<regex::Regex> = LazyLock::new(|| {
    util::re(
        r"(?i)शेत|शेती|शेतकरी|पीक|पिक|कृषि|कृषी|किसान|खेती|फसल|बागायत|फळबाग|फलोत्पादन|भाजीपाला|सब्ज़ी|सब्जी|बियाण|बीज|खत|उर्वरक|खाद|सिंचन|सिंचाई|ठिबक|मंडी|बाजार समिती|हमीभाव|दूध|पशु|गाय|म्हैस|शेळी|कोंबडी|मत्स्य|ऊस|कापूस|सोयाबीन|कांदा|गहू|गेहूं|धान|भात|तूर|हरभरा|डाळिंब|द्राक्ष|केळी|हळद|मका|ज्वारी|बाजरी|पाऊस|हवामान|मौसम|बारिश|(?-u:\b)(farm|farmer|farming|agri|agriculture|crop|crops|harvest|sowing|kharif|rabi|mandi|msp|fertili[sz]er|seed|irrigation|dairy|livestock|horticulture|monsoon|rainfall|pesticide|tractor)(?-u:\b)",
    )
});

/* ---------- tiny XML/HTML helpers ---------- */
fn cdata(s: &str) -> String {
    static R: LazyLock<regex::Regex> = LazyLock::new(|| util::re(r"<!\[CDATA\[([\s\S]*?)\]\]>"));
    R.replace_all(s, "$1").into_owned()
}
static TAG_RE: LazyLock<Mutex<HashMap<String, regex::Regex>>> = LazyLock::new(|| Mutex::new(HashMap::new()));
fn cached_re(key: String, pat: impl FnOnce() -> String) -> regex::Regex {
    let mut m = TAG_RE.lock().unwrap();
    m.entry(key).or_insert_with(|| util::re(&pat())).clone()
}
pub fn tag_text(block: &str, name: &str) -> String {
    let r = cached_re(format!("t|{}", name), || format!(r"(?i)<{}(?:\s[^>]*)?>([\s\S]*?)</{}>", regex::escape(name), regex::escape(name)));
    r.captures(block).map(|c| cdata(&c[1]).trim().to_string()).unwrap_or_default()
}
pub fn tag_attr(block: &str, name: &str, attr: &str) -> String {
    let r =
        cached_re(format!("a|{}|{}", name, attr), || format!(r#"(?i)<{}\s[^>]*{}\s*=\s*["']([^"']+)["']"#, regex::escape(name), regex::escape(attr)));
    r.captures(block).map(|c| decode_ent(&c[1])).unwrap_or_default()
}
fn first_img(html: &str) -> String {
    static R: LazyLock<regex::Regex> = LazyLock::new(|| util::re(r#"(?i)<img[^>]+src\s*=\s*["']([^"']+)["']"#));
    R.captures(&decode_ent(html)).map(|c| c[1].to_string()).unwrap_or_default()
}
fn abs_url(u: &str, base: &str) -> String {
    util::abs_url(u, base)
}

/// Ask image servers for a large version of a picture (news photos were small thumbnails).
pub fn hd_img(u: &str) -> String {
    if u.is_empty() {
        return String::new();
    }
    static CDN: LazyLock<regex::Regex> = LazyLock::new(|| util::re(r"images\.assettype\.com|gumlet|imgix|cloudinary|\?w=\d+"));
    static W: LazyLock<regex::Regex> = LazyLock::new(|| util::re(r"([?&])w=\d+"));
    static H: LazyLock<regex::Regex> = LazyLock::new(|| util::re(r"([?&])h=\d+&?"));
    static HINDU: LazyLock<regex::Regex> = LazyLock::new(|| util::re(r"/(LANDSCAPE|SQUARE|FREE|PORTRAIT|ALTERNATES)_(\d{2,3})/"));
    static GNEWS: LazyLock<regex::Regex> = LazyLock::new(|| util::re(r"(?i)(googleusercontent\.com/[^=\s]+)=[a-z0-9-]+$"));
    static WP: LazyLock<regex::Regex> = LazyLock::new(|| util::re(r"(?i)-\d{2,4}x\d{2,4}(\.(?:jpe?g|png|webp))(\?|$)"));
    static WIKI: LazyLock<regex::Regex> = LazyLock::new(|| util::re(r"/thumb/(.+?)/\d+px-([^/?]+)$"));
    static GW: LazyLock<fancy_regex::Regex> = LazyLock::new(|| util::fre(r"(?i)([?&])(w|width|imwidth|im_w)=\d{2,3}(?=&|$)"));
    static GH: LazyLock<fancy_regex::Regex> = LazyLock::new(|| util::fre(r"(?i)([?&])(h|height)=\d{2,3}(?=&|$)"));
    static TOI: LazyLock<regex::Regex> = LazyLock::new(|| util::re(r"(?i)width-\d{2,3},height-\d{2,3}"));
    static NDTV: LazyLock<regex::Regex> = LazyLock::new(|| util::re(r"(?i)(width=)\d{2,3}(,height=)\d{2,3}"));
    static ZEE: LazyLock<regex::Regex> = LazyLock::new(|| util::re(r"(?i)/styles/[a-z0-9_]+/public/"));
    static HT: LazyLock<regex::Regex> = LazyLock::new(|| util::re(r"(?i)/(\d{2,3})x(\d{2,3})/((?:[^/]+)\.(?:jpe?g|png|webp))"));
    let mut x = u.to_string();
    if CDN.is_match(&x) {
        x = W.replace_all(&x, "${1}w=1200").into_owned();
        x = H.replace_all(&x, "${1}").into_owned();
    }
    x = HINDU
        .replace_all(&x, |c: &regex::Captures| format!("/{}_1200/", if &c[1] == "ALTERNATES" { "ALTERNATES" } else { "LANDSCAPE" }))
        .into_owned();
    x = GNEWS.replace(&x, "${1}=w1200").into_owned();
    x = WP.replace(&x, "${1}${2}").into_owned();
    x = WIKI.replace(&x, "/thumb/${1}/1280px-${2}").into_owned();
    x = GW.replace_all(&x, "${1}${2}=1200").into_owned();
    x = GH.replace_all(&x, "${1}${2}=675").into_owned();
    x = TOI.replace(&x, "width-1200,height-675").into_owned();
    x = NDTV.replace(&x, "${1}1200${2}675").into_owned();
    x = ZEE.replace(&x, "/").into_owned();
    x = HT
        .replace(&x, |c: &regex::Captures| if c[1].parse::<u32>().unwrap_or(9999) < 1000 { format!("/1600x900/{}", &c[3]) } else { c[0].to_string() })
        .into_owned();
    x
}
fn small_img(u: &str) -> bool {
    static R: LazyLock<regex::Regex> =
        LazyLock::new(|| util::re(r"(?i)media:thumbnail|=s\d{2,3}|_(1\d\d|2\d\d)/|w=(1\d\d|2\d\d|3\d\d)(?-u:\b)|thumb"));
    u.is_empty() || R.is_match(u)
}
fn ascii_word(s: &str) -> String {
    s.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '_').collect()
}

#[derive(Clone, Debug)]
pub struct Item {
    pub title: String,
    pub summary: String,
    pub url: String,
    pub image: String,
    pub thumb: Value,
    pub date: i64,
    pub source: String,
    pub lang: String,
    pub sections: Vec<String>,
    pub id: String,
    pub priority: i64,
    pub cat: String,
}
impl Item {
    fn to_json(&self) -> Value {
        json!({"title": self.title, "summary": self.summary, "url": self.url, "image": self.image, "thumb": self.thumb, "date": self.date, "source": self.source, "lang": self.lang, "id": self.id, "priority": self.priority, "cat": self.cat})
    }
}
fn thumb_truthy(v: &Value) -> bool {
    util::truthy(Some(v))
}

pub fn parse_feed(xml: &str, src: &Feed) -> Vec<Item> {
    static ITEM: LazyLock<regex::Regex> = LazyLock::new(|| util::re(r"(?i)<item[\s>][\s\S]*?</item>"));
    static ENTRY: LazyLock<regex::Regex> = LazyLock::new(|| util::re(r"(?i)<entry[\s>][\s\S]*?</entry>"));
    static ENCL: LazyLock<regex::Regex> = LazyLock::new(|| util::re(r#"(?i)<enclosure[^>]+type=["']image"#));
    static CAT: LazyLock<regex::Regex> = LazyLock::new(|| util::re(r"(?i)<category[^>]*>[\s\S]*?</category>"));
    static WS: LazyLock<regex::Regex> = LazyLock::new(|| util::re(r"\s+"));
    let mut blocks: Vec<&str> = ITEM.find_iter(xml).map(|m| m.as_str()).collect();
    if blocks.is_empty() {
        blocks = ENTRY.find_iter(xml).map(|m| m.as_str()).collect();
    }
    let mut out = Vec::new();
    for b in blocks {
        let mut title = strip_html(&tag_text(b, "title"));
        let source = strip_html(&tag_text(b, "source"));
        if !source.is_empty() {
            let suf = format!(" - {}", source);
            if title.ends_with(&suf) {
                title = title[..title.len() - suf.len()].trim().to_string();
            }
        }
        let mut link = strip_html(&tag_text(b, "link"));
        if link.is_empty() {
            link = tag_attr(b, "link", "href");
        }
        let mut raw_desc = tag_text(b, "description");
        for n in ["content:encoded", "summary", "content"] {
            if raw_desc.is_empty() {
                raw_desc = tag_text(b, n);
            }
        }
        let mut summary = strip_html(&raw_desc);
        if !summary.is_empty() && !title.is_empty() {
            let t40 = js_slice(&ascii_word(&title), 40);
            if ascii_word(&summary).starts_with(&t40) {
                summary.clear();
            }
        }
        if !source.is_empty() && summary == source {
            summary.clear();
        }
        let mc = tag_attr(b, "media:content", "url");
        let mt = tag_attr(b, "media:thumbnail", "url");
        let thumb = mc.is_empty() && !mt.is_empty();
        let mut image = if !mc.is_empty() { mc } else { mt };
        if image.is_empty() && ENCL.is_match(b) {
            image = tag_attr(b, "enclosure", "url");
        }
        if image.is_empty() {
            image = first_img(&tag_text(b, "content:encoded"));
        }
        if image.is_empty() {
            image = first_img(&raw_desc);
        }
        let mut ds = tag_text(b, "pubDate");
        for n in ["dc:date", "published", "updated"] {
            if ds.is_empty() {
                ds = tag_text(b, n);
            }
        }
        let d = util::parse_date(&strip_html(&ds));
        let cats: Vec<String> = CAT.find_iter(b).map(|c| WS.replace_all(&strip_html(c.as_str()).to_lowercase(), "-").into_owned()).collect();
        let thumb_v = if thumb {
            json!(true)
        } else if image.is_empty() {
            json!("")
        } else {
            json!(small_img(&image))
        };
        let img = if image.is_empty() { String::new() } else { hd_img(&abs_url(&image, &link)) };
        let src_name = if src.id.starts_with("gn-") {
            if source.is_empty() {
                src.name.clone()
            } else {
                source.clone()
            }
        } else {
            src.name.clone()
        };
        if title.is_empty() || link.is_empty() {
            continue;
        }
        out.push(Item {
            title,
            summary: clip(&summary, 280),
            url: link,
            image: img,
            thumb: thumb_v,
            date: d.unwrap_or(0),
            source: src_name,
            lang: src.lang.clone(),
            sections: cats,
            id: String::new(),
            priority: 0,
            cat: String::new(),
        });
    }
    out
}

async fn get_text(url: &str, max: Option<usize>) -> Result<String, String> {
    net::get_text(url, &[("user-agent", UA), ("accept", ACCEPT), ("accept-language", ACCEPT_LANG)], 9000, max).await
}

async fn fetch_quintype(src: &Feed) -> Result<Vec<Item>, String> {
    let base = src.base.trim_end_matches('/').to_string();
    let fields = "id,headline,subheadline,slug,url,hero-image-s3-key,published-at,sections,summary,seo";
    let try_api = async {
        let txt = get_text(&format!("{}/api/v1/stories?limit={}&fields={}", base, max_or(src, 60), fields), None).await?;
        let j: Value = serde_json::from_str(&txt).map_err(|_| "bad JSON".to_string())?;
        let list: Vec<Item> = j
            .get("stories")
            .and_then(|s| s.as_array())
            .map(|l| {
                l.iter()
                    .filter_map(|s| {
                        let seo = s.get("seo").cloned().unwrap_or(json!({}));
                        let key = s.get("hero-image-s3-key").filter(|k| util::truthy(Some(k)));
                        let mut sum = util::gs(s, "summary");
                        if sum.is_empty() {
                            sum = util::gs(s, "subheadline");
                        }
                        if sum.is_empty() {
                            sum = util::gs(&seo, "meta-description");
                        }
                        let title = strip_html(&util::gs(s, "headline"));
                        if title.is_empty() {
                            return None;
                        }
                        let url = {
                            let u = util::gs(s, "url");
                            if u.is_empty() {
                                format!("{}/{}", base, util::gs(s, "slug").trim_start_matches('/'))
                            } else {
                                u
                            }
                        };
                        let image = key
                            .map(|k| {
                                format!(
                                    "https://images.assettype.com/{}?w=1200&auto=format%2Ccompress",
                                    util::js_string(k).split('/').map(util::enc_component).collect::<Vec<_>>().join("/")
                                )
                            })
                            .unwrap_or_default();
                        let d = util::js_num(s.get("published-at"));
                        let sections = s
                            .get("sections")
                            .and_then(|x| x.as_array())
                            .map(|l| {
                                l.iter()
                                    .map(|x| {
                                        let v = util::gs(x, "slug");
                                        (if v.is_empty() { util::gs(x, "name") } else { v }).to_lowercase()
                                    })
                                    .collect()
                            })
                            .unwrap_or_default();
                        Some(Item {
                            title,
                            summary: clip(&strip_html(&sum), 280),
                            url,
                            image,
                            thumb: json!(false),
                            date: if d.is_finite() && d != 0.0 { d as i64 } else { 0 },
                            source: src.name.clone(),
                            lang: src.lang.clone(),
                            sections,
                            id: String::new(),
                            priority: 0,
                            cat: String::new(),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
        if list.is_empty() {
            Err("no stories".to_string())
        } else {
            Ok(list)
        }
    };
    match try_api.await {
        Ok(l) => Ok(l),
        Err(_) => {
            let xml = get_text(&format!("{}/stories.rss", base), None).await?;
            Ok(parse_feed(&xml, src))
        } /* Quintype sites also publish an RSS feed */
    }
}
async fn fetch_source(src: &Feed) -> Result<Vec<Item>, String> {
    if src.kind == "quintype" {
        return fetch_quintype(src).await;
    }
    Ok(parse_feed(&get_text(&src.url, None).await?, src))
}

/* ---------- missing photos / summaries from the article page (og:image, og:description) ---------- */
pub fn meta_tag(html: &str, p: &str) -> Option<String> {
    let a =
        cached_re(format!("m1|{}", p), || format!(r#"(?i)<meta[^>]+(?:property|name)=["']{}["'][^>]*content=["']([^"']+)["']"#, regex::escape(p)));
    let b =
        cached_re(format!("m2|{}", p), || format!(r#"(?i)<meta[^>]+content=["']([^"']+)["'][^>]*(?:property|name)=["']{}["']"#, regex::escape(p)));
    a.captures(html).or_else(|| b.captures(html)).map(|c| c[1].to_string())
}

pub struct NewsData {
    pub updated: u64,
    pub items: Vec<Value>,
    pub sources: Vec<Value>,
}
/// Page pictures already looked up (address → (picture, title)), with the order they were added for trimming.
type OgCache = (HashMap<String, (String, String)>, std::collections::VecDeque<String>);

pub struct NewsState {
    cur: Mutex<Arc<NewsData>>,
    busy: Mutex<Option<Shared<BoxFuture<'static, Arc<NewsData>>>>>,
    og: Mutex<OgCache>,
    pub feeds: Vec<Feed>,
}
impl NewsState {
    pub fn new(feeds: Vec<Feed>) -> NewsState {
        NewsState {
            cur: Mutex::new(Arc::new(NewsData { updated: 0, items: vec![], sources: vec![] })),
            busy: Mutex::new(None),
            og: Mutex::new((HashMap::new(), Default::default())),
            feeds,
        }
    }
}

async fn enrich_one(url: String) -> (String, String) {
    if let Some(v) = app().news.og.lock().unwrap().0.get(&url).cloned() {
        return v;
    }
    let og = match get_text(&url, Some(250000)).await {
        Ok(html) => {
            let m = |p: &str| meta_tag(&html, p).map(|v| decode_ent(&v)).unwrap_or_default();
            let mut img = m("og:image");
            if img.is_empty() {
                img = m("twitter:image");
            }
            let mut desc = m("og:description");
            if desc.is_empty() {
                desc = m("description");
            }
            (img, desc)
        }
        Err(_) => (String::new(), String::new()),
    };
    let mut c = app().news.og.lock().unwrap();
    if !c.0.contains_key(&url) {
        c.1.push_back(url.clone());
    }
    c.0.insert(url, og.clone());
    while c.0.len() > 2000 {
        if let Some(o) = c.1.pop_front() {
            c.0.remove(&o);
        } else {
            break;
        }
    }
    og
}

fn norm_title(s: &str) -> String {
    js_slice(&s.to_lowercase().chars().filter(|c| c.is_alphanumeric()).collect::<String>(), 70)
}

async fn refresh_news() -> Arc<NewsData> {
    let a = app();
    let feeds = &a.news.feeds;
    let main: Vec<Feed> = feeds.iter().filter(|s| s.only_if_empty.is_empty()).cloned().collect();
    let mut results: Vec<(Feed, Vec<Item>, Option<String>)> = futures_util::future::join_all(main.into_iter().map(|s| async move {
        match fetch_source(&s).await {
            Ok(l) => (s, l, None),
            Err(e) => (s, vec![], Some(e)),
        }
    }))
    .await;
    for f in feeds.iter().filter(|s| !s.only_if_empty.is_empty()) {
        if results.iter().any(|r| r.0.id == f.only_if_empty && !r.1.is_empty()) {
            continue;
        }
        match fetch_source(f).await {
            Ok(l) => results.push((f.clone(), l, None)),
            Err(e) => results.push((f.clone(), vec![], Some(e))),
        }
    }
    let mut status: Vec<Value> = Vec::new();
    let mut all: Vec<Item> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    for (s, l, e) in results {
        let mut st = json!({"id": s.id, "name": s.name, "ok": e.is_none(), "count": l.len()});
        if let Some(e) = &e {
            st["error"] = json!(js_slice(e, 120));
            eprintln!("[ankurit] news source {} failed: {}", s.id, e);
        }
        status.push(st);
        for mut it in l.into_iter().take(max_or(&s, 20)) {
            let k = norm_title(&it.title);
            if k.is_empty() || seen.contains(&k) || seen.contains(&it.url) {
                continue;
            }
            seen.insert(k);
            seen.insert(it.url.clone());
            let b64: String = util::base64(it.url.as_bytes()).chars().filter(|c| c.is_ascii_alphanumeric()).collect();
            it.id = {
                let c: Vec<char> = b64.chars().collect();
                c[c.len().saturating_sub(16)..].iter().collect()
            };
            it.priority = if s.id.starts_with("agrowon") { 1 } else { 0 };
            all.push(it);
        }
    }
    {
        let cur = a.news.cur.lock().unwrap().clone();
        if all.is_empty() && !cur.items.is_empty() {
            let keep = Arc::new(NewsData { updated: cur.updated, items: cur.items.clone(), sources: status });
            *a.news.cur.lock().unwrap() = keep.clone();
            return keep; /* keep old news if everything failed */
        }
    }
    static GNEWS: LazyLock<regex::Regex> = LazyLock::new(|| util::re(r"news\.google\.com"));
    let need: Vec<usize> = all
        .iter()
        .enumerate()
        .filter(|(_, x)| x.image.is_empty() || thumb_truthy(&x.thumb) || x.summary.is_empty())
        .map(|(i, _)| i)
        .take(50)
        .collect();
    let jobs: Vec<(usize, String)> = need.into_iter().filter(|i| !GNEWS.is_match(&all[*i].url)).map(|i| (i, all[i].url.clone())).collect();
    let got: Vec<(usize, (String, String))> = futures_util::stream::StreamExt::collect(futures_util::stream::StreamExt::buffer_unordered(
        futures_util::stream::iter(jobs.into_iter().map(|(i, u)| async move { (i, enrich_one(u).await) })),
        6,
    ))
    .await;
    for (i, (img, desc)) in got {
        let it = &mut all[i];
        if (it.image.is_empty() || thumb_truthy(&it.thumb)) && !img.is_empty() {
            it.image = hd_img(&abs_url(&img, &it.url));
            it.thumb = json!(false);
        }
        if it.summary.is_empty() && !desc.is_empty() {
            it.summary = clip(&strip_html(&desc), 280);
        }
    }
    let now = now_ms() as i64;
    for it in all.iter_mut() {
        if it.date == 0 || it.date > now + 3_600_000 {
            it.date = now;
        }
        it.cat = classify(&it.title, &it.summary, &it.sections).to_string();
    }
    /* keep the feed about farming: an uncategorised story stays only if it mentions farming at all */
    let kept: Vec<Item> = all.iter().filter(|it| it.cat != "other" || FARM_RE.is_match(&format!("{} {}", it.title, it.summary))).cloned().collect();
    if kept.len() >= 10 {
        all = kept;
    }
    all.sort_by_key(|i| std::cmp::Reverse(i.date));
    let items: Vec<Value> = all.iter().take(220).map(|i| i.to_json()).collect();
    let used: Vec<String> =
        status.iter().filter(|s| s["count"].as_u64().unwrap_or(0) > 0).map(|s| format!("{}({})", util::gs(s, "id"), s["count"])).collect();
    eprintln!("[ankurit] News refreshed: {} stories from {}", items.len(), if used.is_empty() { "no sources".to_string() } else { used.join(", ") });
    let n = Arc::new(NewsData { updated: now as u64, items, sources: status });
    *a.news.cur.lock().unwrap() = n.clone();
    n
}

pub fn get_news(force: bool) -> BoxFuture<'static, Arc<NewsData>> {
    let a = app();
    let cur = a.news.cur.lock().unwrap().clone();
    let stale = now_ms().saturating_sub(cur.updated) > a.cfg.news_ttl_ms;
    let mut busy = a.news.busy.lock().unwrap();
    if (stale || force) && busy.is_none() {
        let fut: Shared<BoxFuture<'static, Arc<NewsData>>> = async move {
            let n = refresh_news().await;
            *app().news.busy.lock().unwrap() = None;
            n
        }
        .boxed()
        .shared();
        tokio::spawn(fut.clone());
        *busy = Some(fut);
    }
    if !cur.items.is_empty() && !force && !(a.cfg.on_vercel && stale) {
        return futures_util::future::ready(cur).boxed();
    } /* serve cached news instantly, refresh in background */
    match busy.clone() {
        Some(f) => f.boxed(),
        None => futures_util::future::ready(cur).boxed(),
    }
}

pub async fn handle(raw_url: &str, ip: &str) -> Response<Body> {
    static REFRESH: LazyLock<regex::Regex> = LazyLock::new(|| util::re(r"[?&]refresh=1"));
    let force = REFRESH.is_match(raw_url) && app().rl.ok(ip, "newsref", 3);
    let n = get_news(force).await;
    util::json(
        200,
        &json!({"updated": n.updated, "items": n.items, "sources": n.sources}),
        Some(if force { "no-store" } else { "public, max-age=60, s-maxage=600, stale-while-revalidate=1800" }),
    )
}

/* =====================================================================
FULL ARTICLE TEXT — so "Simple words" explains the whole news, not only the headline.
Only for links that are in our own news list (safe).
===================================================================== */
pub struct ArticleState {
    pub cache: util::TtlCache<(String, String)>,
}
impl Default for ArticleState {
    fn default() -> Self {
        ArticleState { cache: util::TtlCache::new(500) }
    }
}

fn og_image(html: &str) -> String {
    for p in ["og:image:secure_url", "og:image", "twitter:image", "twitter:image:src"] {
        if let Some(v) = meta_tag(html, p) {
            let v = v.replace("&amp;", "&");
            if !v.is_empty() {
                return v;
            }
        }
    }
    String::new()
}

pub fn extract_article(html: &str) -> String {
    static LD: LazyLock<regex::Regex> = LazyLock::new(|| util::re(r"(?i)<script[^>]+application/ld\+json[^>]*>[\s\S]*?</script>"));
    static OPEN: LazyLock<regex::Regex> = LazyLock::new(|| util::re(r"(?i)^<script[^>]*>"));
    static CLOSE: LazyLock<regex::Regex> = LazyLock::new(|| util::re(r"(?i)</script>$"));
    static ART: LazyLock<regex::Regex> = LazyLock::new(|| util::re(r"(?i)<article[\s\S]*?</article>"));
    static P: LazyLock<regex::Regex> = LazyLock::new(|| util::re(r"(?i)<p[\s>][\s\S]*?</p>"));
    static JUNK: LazyLock<regex::Regex> =
        LazyLock::new(|| util::re(r"(?i)(cookie|subscribe|copyright|all rights reserved|download app|follow us|whatsapp channel)"));
    static WS2: LazyLock<regex::Regex> = LazyLock::new(|| util::re(r"\s{2,}"));
    let mut body = String::new();
    for blk in LD.find_iter(html) {
        let raw = OPEN.replace(blk.as_str(), "");
        let raw = CLOSE.replace(&raw, "");
        let Ok(j) = serde_json::from_str::<Value>(&raw) else { continue };
        let list: Vec<Value> = match &j {
            Value::Array(l) => l.clone(),
            _ => match j.get("@graph") {
                Some(Value::Array(g)) => g.clone(),
                Some(g) if util::truthy(Some(g)) => continue,
                _ => vec![j.clone()],
            },
        };
        for it in &list {
            if let Some(ab) = it.get("articleBody").filter(|v| util::truthy(Some(v))) {
                let s = util::js_string(ab);
                if util::js_len(&s) > util::js_len(&body) {
                    body = s;
                }
            }
        }
    }
    if util::js_len(&body) < 300 {
        let area = ART.find(html).map(|m| m.as_str()).unwrap_or(html);
        let paras: Vec<String> = P.find_iter(area).map(|m| strip_html(m.as_str())).filter(|p| util::js_len(p) > 50 && !JUNK.is_match(p)).collect();
        let joined = paras.join("\n");
        if util::js_len(&joined) > util::js_len(&body) {
            body = joined;
        }
    }
    js_slice(&WS2.replace_all(&strip_html(&body), " "), 6000)
}

pub async fn handle_article(qm: &HashMap<String, String>) -> Response<Body> {
    let a = app();
    let url = util::q(qm, "url").to_string();
    let find = |n: &NewsData| n.items.iter().any(|i| i["url"].as_str() == Some(url.as_str()));
    let cur = a.news.cur.lock().unwrap().clone();
    let mut found = find(&cur);
    /* on Vercel each function starts with empty memory: load the feed list once so known articles can be read */
    if !found && !url.is_empty() && cur.items.is_empty() {
        let n = get_news(false).await;
        found = find(&n) || find(&a.news.cur.lock().unwrap().clone());
    }
    if !found {
        return util::json(404, &json!({"text": ""}), None);
    }
    if url.contains("news.google.com") {
        return util::json(200, &json!({"text": "", "note": "redirect_link"}), None);
    }
    if let Some((_, (text, image))) = a.article.cache.get_any(&url) {
        return util::json(200, &json!({"text": text, "image": image}), Some("public, max-age=3600"));
    }
    match get_text(&url, Some(900000)).await {
        Ok(html) => {
            let og = og_image(&html);
            let mut image = if og.is_empty() { String::new() } else { hd_img(&abs_url(&og, &url)) };
            let lower = image.to_ascii_lowercase();
            if !(lower.starts_with("http://") || lower.starts_with("https://")) {
                image.clear();
            }
            let text = extract_article(&html);
            a.article.cache.set(&url, (text.clone(), image.clone()));
            util::json(200, &json!({"text": text, "image": image}), Some("public, max-age=3600"))
        }
        Err(_) => util::json(200, &json!({"text": "", "image": ""}), None),
    }
}
