//! CROP PHOTOS — your own photos first (public/img/crops), then photos you picked (crop-photos.json),
//! then an automatic Wikimedia Commons photo of each crop (cached for 7 days).

use crate::app;
use crate::util::{self, now_ms};
use crate::weather::get_json;
use futures_util::future::{BoxFuture, FutureExt, Shared};
use serde_json::{json, Map, Value};
use std::collections::{HashMap, HashSet};
use std::sync::{LazyLock, Mutex};

include!(concat!(env!("OUT_DIR"), "/img_index.rs"));

pub const CROP_WIKI: &[(&str, &str)] = &[
    ("rice", "Rice"),
    ("wheat", "Wheat"),
    ("jowar", "Sorghum bicolor"),
    ("bajra", "Pearl millet"),
    ("maize", "Maize"),
    ("ragi", "Eleusine coracana"),
    ("vari", "Panicum sumatrense"),
    ("tur", "Pigeon pea"),
    ("chana", "Chickpea"),
    ("moong", "Mung bean"),
    ("urad", "Vigna mungo"),
    ("matki", "Vigna aconitifolia"),
    ("chavali", "Cowpea"),
    ("kulith", "Macrotyloma uniflorum"),
    ("masoor", "Lentil"),
    ("pavta", "Lablab"),
    ("rajma", "Kidney bean"),
    ("soybean", "Soybean"),
    ("groundnut", "Peanut"),
    ("mustard", "Brassica juncea"),
    ("sunflower", "Common sunflower"),
    ("safflower", "Safflower"),
    ("sesame", "Sesame"),
    ("niger", "Guizotia abyssinica"),
    ("linseed", "Flax"),
    ("castor", "Ricinus"),
    ("cotton", "Cotton"),
    ("sugarcane", "Sugarcane"),
    ("mulberry", "Morus alba"),
    ("betel", "Betel"),
    ("arecanut", "Areca nut"),
    ("turmeric", "Turmeric"),
    ("chilli", "Chili pepper"),
    ("garlic", "Garlic"),
    ("ginger", "Ginger"),
    ("blackpepper", "Black pepper"),
    ("onion", "Onion"),
    ("tomato", "Tomato"),
    ("potato", "Potato"),
    ("brinjal", "Eggplant"),
    ("okra", "Okra"),
    ("cabbage", "Cabbage"),
    ("cauliflower", "Cauliflower"),
    ("cucumber", "Cucumber"),
    ("bottlegourd", "Calabash"),
    ("bittergourd", "Momordica charantia"),
    ("ridgegourd", "Luffa acutangula"),
    ("spongegourd", "Luffa aegyptiaca"),
    ("snakegourd", "Trichosanthes cucumerina"),
    ("pumpkin", "Pumpkin"),
    ("ivygourd", "Coccinia grandis"),
    ("drumstick", "Moringa oleifera"),
    ("clusterbean", "Guar"),
    ("frenchbean", "Green bean"),
    ("ghevada", "Hyacinth bean"),
    ("carrot", "Carrot"),
    ("radish", "Radish"),
    ("beetroot", "Beetroot"),
    ("sweetpotato", "Sweet potato"),
    ("peas", "Pea"),
    ("capsicum", "Bell pepper"),
    ("colocasia", "Taro"),
    ("suran", "Amorphophallus paeoniifolius"),
    ("methi", "Fenugreek"),
    ("palak", "Spinach"),
    ("kothimbir", "Coriander"),
    ("shepu", "Dill"),
    ("lalmath", "Amaranthus tricolor"),
    ("ambadi", "Roselle (plant)"),
    ("mint", "Mentha"),
    ("curryleaf", "Curry tree"),
    ("banana", "Banana"),
    ("pomegranate", "Pomegranate"),
    ("mango", "Mango"),
    ("lime", "Key lime"),
    ("chiku", "Sapodilla"),
    ("guava", "Common guava"),
    ("custardapple", "Annona squamosa"),
    ("grapes", "Grape"),
    ("orange", "Mandarin orange"),
    ("mosambi", "Citrus limetta"),
    ("fig", "Common fig"),
    ("cashew", "Cashew"),
    ("coconut", "Coconut"),
    ("jackfruit", "Jackfruit"),
    ("kokum", "Garcinia indica"),
    ("jamun", "Syzygium cumini"),
    ("ber", "Ziziphus mauritiana"),
    ("amla", "Phyllanthus emblica"),
    ("tamarind", "Tamarind"),
    ("watermelon", "Watermelon"),
    ("muskmelon", "Muskmelon"),
    ("marigold", "Tagetes erecta"),
    ("rose", "Rose"),
    ("shevanti", "Chrysanthemum"),
    ("tuberose", "Polianthes tuberosa"),
    ("mogra", "Jasminum sambac"),
    ("aster", "Callistephus"),
    ("lucerne", "Alfalfa"),
    ("napier", "Cenchrus purpureus"),
    ("dragonfruit", "Pitaya"),
    ("avocado", "Avocado"),
    ("strawberry", "Strawberry"),
    ("broccoli", "Broccoli"),
    ("ccapsicum", "Capsicum"),
    ("cherrytomato", "Cherry tomato"),
    ("zucchini", "Zucchini"),
    ("lettuce", "Iceberg lettuce"),
    ("quinoa", "Quinoa"),
    ("chia", "Salvia hispanica"),
    ("kiwi", "Kiwifruit"),
    ("blueberry", "Blueberry"),
    ("passionfruit", "Passiflora edulis"),
    ("saffron", "Saffron"),
    ("mushroom", "Pleurotus ostreatus"),
    ("papaya", "Papaya"),
    ("datepalm", "Phoenix dactylifera"),
    ("sweetcorn", "Sweet corn"),
];
const CROP_WIKI_ALT: &[(&str, &str)] = &[
    ("vari", "Little millet"),
    ("jowar", "Sorghum"),
    ("ragi", "Finger millet"),
    ("matki", "Moth bean"),
    ("kulith", "Horse gram"),
    ("pavta", "Lablab purpureus"),
    ("ghevada", "Lablab"),
    ("rajma", "Common bean"),
    ("niger", "Niger seed"),
    ("castor", "Castor oil plant"),
    ("mulberry", "Mulberry"),
    ("betel", "Piper betle"),
    ("arecanut", "Areca catechu"),
    ("bottlegourd", "Lagenaria siceraria"),
    ("bittergourd", "Bitter melon"),
    ("ridgegourd", "Luffa"),
    ("spongegourd", "Luffa cylindrica"),
    ("snakegourd", "Snake gourd"),
    ("ivygourd", "Ivy gourd"),
    ("drumstick", "Moringa"),
    ("clusterbean", "Cyamopsis tetragonoloba"),
    ("suran", "Elephant foot yam"),
    ("lalmath", "Amaranth"),
    ("ambadi", "Hibiscus sabdariffa"),
    ("mint", "Mentha spicata"),
    ("curryleaf", "Murraya koenigii"),
    ("lime", "Lime (fruit)"),
    ("chiku", "Manilkara zapota"),
    ("custardapple", "Sugar-apple"),
    ("orange", "Orange (fruit)"),
    ("mosambi", "Sweet lemon"),
    ("kokum", "Kokum"),
    ("jamun", "Jambul"),
    ("ber", "Indian jujube"),
    ("amla", "Indian gooseberry"),
    ("tuberose", "Tuberose"),
    ("mogra", "Arabian jasmine"),
    ("aster", "Callistephus chinensis"),
    ("napier", "Napier grass"),
    ("lucerne", "Medicago sativa"),
    ("lettuce", "Lettuce"),
    ("passionfruit", "Passion fruit"),
    ("mushroom", "Oyster mushroom"),
    ("chia", "Chia seed"),
    ("ccapsicum", "Bell pepper"),
    ("marigold", "Tagetes"),
    ("shevanti", "Chrysanthemum indicum"),
    ("dragonfruit", "Selenicereus undatus"),
    ("vigna", ""),
    ("colocasia", "Colocasia esculenta"),
];
const FRUIT_IDS: &str = "banana pomegranate mango lime chiku guava custardapple grapes orange mosambi fig cashew coconut jackfruit kokum jamun ber amla tamarind watermelon muskmelon dragonfruit avocado strawberry kiwi blueberry passionfruit papaya datepalm cherrytomato";
const FLOWER_IDS: &str = "marigold rose shevanti tuberose mogra aster saffron";
const PHOTO_Q: &[(&str, &str)] = &[
    ("rice", "paddy field rice India"),
    ("wheat", "wheat field"),
    ("jowar", "sorghum field"),
    ("bajra", "pearl millet field"),
    ("maize", "maize field"),
    ("ragi", "finger millet field"),
    ("vari", "little millet"),
    ("tur", "pigeon pea pods plant"),
    ("chana", "chickpea plant pods"),
    ("moong", "mung bean plant"),
    ("urad", "black gram plant"),
    ("matki", "moth bean plant"),
    ("chavali", "cowpea pods"),
    ("kulith", "horse gram plant"),
    ("masoor", "lentil plant"),
    ("pavta", "lablab beans pods"),
    ("rajma", "kidney bean plant"),
    ("soybean", "soybean field"),
    ("groundnut", "peanut plant field"),
    ("mustard", "mustard field flowers"),
    ("sunflower", "sunflower field"),
    ("safflower", "safflower field"),
    ("sesame", "sesame plant flowers"),
    ("niger", "Guizotia abyssinica field"),
    ("linseed", "flax field"),
    ("castor", "castor plant"),
    ("cotton", "cotton field bolls"),
    ("sugarcane", "sugarcane field"),
    ("mulberry", "mulberry plantation sericulture"),
    ("betel", "betel leaf vine"),
    ("arecanut", "areca nut palm"),
    ("turmeric", "turmeric plant field"),
    ("chilli", "chilli plant green chillies"),
    ("garlic", "garlic bulbs field"),
    ("ginger", "ginger plant"),
    ("blackpepper", "black pepper vine berries"),
    ("onion", "onion field"),
    ("tomato", "tomato plant fruits"),
    ("potato", "potato field"),
    ("brinjal", "brinjal plant"),
    ("okra", "okra plant"),
    ("cabbage", "cabbage field"),
    ("cauliflower", "cauliflower field"),
    ("capsicum", "capsicum plant"),
    ("cucumber", "cucumber plant"),
    ("bottlegourd", "bottle gourd vine"),
    ("bittergourd", "bitter gourd vine"),
    ("ridgegourd", "ridge gourd vine"),
    ("spongegourd", "sponge gourd vine"),
    ("snakegourd", "snake gourd"),
    ("pumpkin", "pumpkin field"),
    ("ivygourd", "ivy gourd tindora"),
    ("drumstick", "moringa pods tree"),
    ("clusterbean", "cluster bean guar plant"),
    ("frenchbean", "green beans plant"),
    ("ghevada", "hyacinth bean pods"),
    ("peas", "green peas pods plant"),
    ("carrot", "carrot harvest"),
    ("radish", "radish harvest"),
    ("beetroot", "beetroot harvest"),
    ("sweetpotato", "sweet potato tubers"),
    ("colocasia", "taro colocasia leaves"),
    ("suran", "elephant foot yam"),
    ("methi", "fenugreek leaves"),
    ("palak", "spinach plants"),
    ("kothimbir", "coriander leaves plant"),
    ("shepu", "dill plant"),
    ("lalmath", "red amaranth leaves"),
    ("ambadi", "roselle plant leaves"),
    ("mint", "mint plant"),
    ("curryleaf", "curry leaves plant"),
    ("lucerne", "alfalfa field"),
    ("napier", "napier grass"),
    ("broccoli", "broccoli plant"),
    ("zucchini", "zucchini plant"),
    ("lettuce", "iceberg lettuce field"),
    ("quinoa", "quinoa field"),
    ("chia", "chia plant"),
    ("mushroom", "oyster mushroom"),
    ("sweetcorn", "sweet corn cob"),
    ("ccapsicum", "red yellow bell peppers"),
];

pub fn crop_title(id: &str) -> Option<&'static str> {
    CROP_WIKI.iter().find(|(k, _)| *k == id).map(|(_, v)| *v)
}
fn is_fruit(id: &str) -> bool {
    FRUIT_IDS.split(' ').any(|x| x == id)
}
fn is_flower(id: &str) -> bool {
    FLOWER_IDS.split(' ').any(|x| x == id)
}

static BAD_PHOTO: LazyLock<regex::Regex> = LazyLock::new(|| {
    util::re(
        r"(?i)((?-u:\b)dish(?-u:\b)|curry|recipe|cooked|(?-u:\b)soup(?-u:\b)|thali|(?-u:\b)sweets?(?-u:\b)|(?-u:\b)cake(?-u:\b)|(?-u:\b)juice(?-u:\b)|(?-u:\b)powder(?-u:\b)|(?-u:\b)flour(?-u:\b)|(?-u:\b)pickle|(?-u:\b)menu(?-u:\b)|(?-u:\b)shop(?-u:\b)|packet|(?-u:\b)bottle|(?-u:\b)maps?(?-u:\b)|diagram|illustration|drawing|(?-u:\b)plate(?-u:\b)|herbarium|köhler|kohler|(?-u:\b)logo|(?-u:\b)stamp|(?-u:\b)icon|(?-u:\b)chart|botanical|engraving|painting|sketch|(?-u:\b)seal(?-u:\b)|(?-u:\b)flag(?-u:\b)|coat of arms|\.svg|\.gif|\.tiff?$)",
    )
});
static GOOD_WORDS: LazyLock<regex::Regex> = LazyLock::new(|| {
    util::re(
        r"(?i)(?-u:\b)(field|fields|farm|farming|plantation|crop|crops|cultivation|cultivated|growing|grown|plant|plants|tree|trees|orchard|garden|flowering|blossom|in bloom|bush|shrub|vine|vineyard|paddy|terrace|agricultur)",
    )
});
static PLACE_WORDS: LazyLock<regex::Regex> = LazyLock::new(|| {
    util::re(
        r"(?i)(?-u:\b)(india|indian|maharashtra|karnataka|gujarat|punjab|kerala|tamil|andhra|telangana|madhya|rajasthan|pune|nashik|satara|kolhapur|vidarbha|marathwada)(?-u:\b)",
    )
});
static WEAK_WORDS: LazyLock<regex::Regex> = LazyLock::new(|| {
    util::re(
        r"(?i)(?-u:\b)(seeds?|grains?|kernels?|market|vendor|stall|sale|selling|harvested|pile|heap|sack|bag|basket|close-?up|macro|cross[ -]?section|sliced|peeled|cut|halved|isolated|white background|studio|leaf spot|disease|blight|rust|pest|insect|larva|caterpillar|damage|infected|microscop|dried|roasted|raw|split|dal)(?-u:\b)",
    )
});
static FRUIT_WORD: LazyLock<regex::Regex> = LazyLock::new(|| util::re(r"(?i)(?-u:\b)fruits?(?-u:\b)"));
static FRUIT_GOOD: LazyLock<regex::Regex> = LazyLock::new(|| util::re(r"(?i)(?-u:\b)(tree|orchard|on the|hanging|bunch)(?-u:\b)"));
static FLOWER_GOOD: LazyLock<regex::Regex> = LazyLock::new(|| util::re(r"(?i)(?-u:\b)(flower|bloom|blossom|field|farm)(?-u:\b)"));

pub fn photo_query(id: &str) -> String {
    if let Some((_, q)) = PHOTO_Q.iter().find(|(k, _)| *k == id) {
        return q.to_string();
    }
    let t = crop_title(id).unwrap_or(id);
    if is_flower(id) {
        format!("{} flower", t)
    } else if is_fruit(id) {
        format!("{} fruit", t)
    } else {
        format!("{} plant", t)
    }
}

fn nnum(v: Option<&Value>) -> f64 {
    v.and_then(|x| x.as_f64()).unwrap_or(0.0)
}

/// Score a Commons photo for a crop card: a sharp, wide, real photo of the plant growing in the field.
fn photo_score(pg: &Value, ii: &Value, id: &str, rank: usize, qi: bool) -> f64 {
    static FILE: LazyLock<regex::Regex> = LazyLock::new(|| util::re(r"^File:"));
    static SEP: LazyLock<regex::Regex> = LazyLock::new(|| util::re(r"[_-]+"));
    let (w, h) = (nnum(ii.get("width")), nnum(ii.get("height")));
    let t = SEP.replace_all(&FILE.replace(&util::js_string_opt(pg.get("title")), ""), " ").into_owned();
    if !util::js_string_opt(ii.get("mime")).contains("jpeg") || BAD_PHOTO.is_match(&t) || w < 800.0 || h < 500.0 {
        return -99.0;
    }
    let ar = w / h;
    let mut sc = 0.0;
    sc += if (1.25..=1.9).contains(&ar) {
        3.0
    } else if (1.0..=2.2).contains(&ar) {
        1.0
    } else {
        -3.0
    };
    sc += if w >= 2400.0 {
        2.0
    } else if w >= 1400.0 {
        1.0
    } else {
        0.0
    };
    if GOOD_WORDS.is_match(&t) {
        sc += 2.0;
    }
    if PLACE_WORDS.is_match(&t) {
        sc += 1.0;
    }
    if WEAK_WORDS.is_match(&t) && !(is_fruit(id) && FRUIT_WORD.is_match(&t)) {
        sc -= 3.0;
    }
    if is_fruit(id) && FRUIT_GOOD.is_match(&t) {
        sc += 1.0;
    }
    if is_flower(id) && FLOWER_GOOD.is_match(&t) {
        sc += 1.0;
    }
    if qi {
        sc += 3.0;
    }
    sc - rank as f64 * 0.15
}

fn sorted_pages(j: &Value) -> Vec<Value> {
    let mut pages: Vec<Value> = j.pointer("/query/pages").and_then(|p| p.as_array()).cloned().unwrap_or_default();
    pages.sort_by(|a, b| nnum(a.get("index")).partial_cmp(&nnum(b.get("index"))).unwrap_or(std::cmp::Ordering::Equal));
    pages
}
async fn commons_search(q: &str, limit: usize) -> Result<Vec<Value>, String> {
    let url = format!("{}/w/api.php?action=query&format=json&formatversion=2&generator=search&gsrnamespace=6&gsrlimit={}&prop=imageinfo&iiprop=url|mime|size&iiurlwidth=1280&gsrsearch={}", app().cfg.commons_base, limit, util::enc_component(&format!("{} filetype:bitmap", q)));
    Ok(sorted_pages(&get_json(&url).await?))
}
fn strip_file(t: &str) -> String {
    static R: LazyLock<regex::Regex> = LazyLock::new(|| util::re(r"(?i)\.[a-z]+$"));
    R.replace(t.strip_prefix("File:").unwrap_or(t), "").into_owned()
}

async fn ranked_photos(id: &str, qs: &[(String, usize)]) -> Vec<(String, String, f64)> {
    let mut out: Vec<(String, String, f64)> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    for (q, n) in qs {
        let Ok(pages) = commons_search(q, *n).await else { continue };
        for (i, pg) in pages.iter().enumerate() {
            let Some(ii) = pg.pointer("/imageinfo/0") else { continue };
            let u = {
                let t = util::js_string_opt(ii.get("thumburl"));
                if t.is_empty() {
                    util::js_string_opt(ii.get("url"))
                } else {
                    t
                }
            };
            if u.is_empty() || seen.contains(&u) {
                continue;
            }
            let sc = photo_score(pg, ii, id, i, false);
            if sc <= -50.0 {
                continue;
            }
            seen.insert(u.clone());
            out.push((u, strip_file(&util::js_string_opt(pg.get("title"))), util::js_round(sc * 100.0) / 100.0));
        }
    }
    out.sort_by(|a, b| b.2.partial_cmp(&a.2).unwrap_or(std::cmp::Ordering::Equal));
    out
}

/// Automatic crop photo: the first good result of a plain Commons search for the crop plant.
async fn first_photo(id: &str) -> Result<Option<String>, String> {
    let url = format!("{}/w/api.php?action=query&format=json&formatversion=2&generator=search&gsrnamespace=6&gsrlimit=8&prop=imageinfo&iiprop=url|mime|size&iiurlwidth=1280&gsrsearch={}", app().cfg.commons_base, util::enc_component(&format!("{} filetype:bitmap", photo_query(id))));
    let pages = sorted_pages(&get_json(&url).await?);
    for pg in &pages {
        let Some(ii) = pg.pointer("/imageinfo/0") else { continue };
        if !util::js_string_opt(ii.get("mime")).contains("jpeg")
            || BAD_PHOTO.is_match(&util::js_string_opt(pg.get("title")))
            || nnum(ii.get("width")) < 500.0
            || nnum(ii.get("height")) < 300.0
        {
            continue;
        }
        let t = util::js_string_opt(ii.get("thumburl"));
        return Ok(Some(if t.is_empty() { util::js_string_opt(ii.get("url")) } else { t }));
    }
    Ok(None)
}

async fn wiki_thumbs(title_of: &[(String, String)]) -> Result<HashMap<String, String>, String> {
    let mut map = HashMap::new();
    for chunk in title_of.chunks(40) {
        let titles: Vec<&str> = chunk.iter().map(|(_, t)| t.as_str()).collect();
        let url = format!(
            "{}/w/api.php?action=query&format=json&formatversion=2&redirects=1&prop=pageimages&piprop=thumbnail&pithumbsize=1280&titles={}",
            app().cfg.wiki_base,
            util::enc_component(&titles.join("|"))
        );
        let j = get_json(&url).await?;
        let qd = j.get("query").cloned().unwrap_or(json!({}));
        let mut back: HashMap<String, Vec<String>> = HashMap::new();
        for (id, t) in chunk {
            back.entry(t.clone()).or_default().push(id.clone());
        }
        let mut links: Vec<Value> = qd.get("normalized").and_then(|x| x.as_array()).cloned().unwrap_or_default();
        links.extend(qd.get("redirects").and_then(|x| x.as_array()).cloned().unwrap_or_default());
        for n in &links {
            let (from, to) = (util::js_string_opt(n.get("from")), util::js_string_opt(n.get("to")));
            if let Some(ids) = back.get(&from).cloned() {
                back.entry(to).or_default().extend(ids);
            }
        }
        for pg in qd.get("pages").and_then(|x| x.as_array()).cloned().unwrap_or_default() {
            let src = pg.pointer("/thumbnail/source").map(util::js_string).unwrap_or_default();
            if src.is_empty() {
                continue;
            }
            if let Some(ids) = back.get(&util::js_string_opt(pg.get("title"))) {
                for id in ids {
                    map.insert(id.clone(), src.clone());
                }
            }
        }
    }
    Ok(map)
}

/* ---------- files in public/img (read from disk; on Vercel the list built into the program is used) ---------- */
fn list_dir(sub: &str) -> Vec<(String, u64)> {
    let dir = app().cfg.public_dir.join("img").join(sub);
    match std::fs::read_dir(&dir) {
        Ok(rd) => {
            let mut v: Vec<(String, u64)> = rd
                .filter_map(|e| e.ok())
                .map(|e| (e.file_name().to_string_lossy().into_owned(), e.metadata().map(|m| m.len()).unwrap_or(0)))
                .collect();
            v.sort();
            v
        }
        Err(_) => {
            let mut v: Vec<(String, u64)> = EMBED_FILES.iter().filter(|(s, _, _)| *s == sub).map(|(_, n, z)| (n.to_string(), *z)).collect();
            v.sort();
            v
        }
    }
}

pub struct PhotoState {
    chosen: Mutex<(u64, Map<String, Value>)>,
    lib: Mutex<(u64, Option<Value>)>,
    crop: Mutex<(u64, Map<String, Value>)>,
    busy: Mutex<Option<Shared<BoxFuture<'static, ()>>>>,
}
fn cache_file() -> std::path::PathBuf {
    let a = app();
    if a.cfg.on_vercel {
        "/tmp/ankurit-crop-photos.json".into()
    } else {
        a.cfg.root_dir.join(".crop-photos.json")
    }
}
impl PhotoState {
    pub fn new(cfg: &crate::config::Config) -> PhotoState {
        let file: std::path::PathBuf = if cfg.on_vercel { "/tmp/ankurit-crop-photos.json".into() } else { cfg.root_dir.join(".crop-photos.json") };
        let mut crop = (0u64, Map::new());
        if let Ok(t) = std::fs::read_to_string(file) {
            if let Ok(j) = serde_json::from_str::<Value>(&t) {
                let at = j.get("at").and_then(|x| x.as_f64()).unwrap_or(0.0) as u64;
                let map = j.get("map").and_then(|m| m.as_object()).cloned().unwrap_or_default();
                crop = (if j.get("v").and_then(|v| v.as_i64()) == Some(5) { at } else { 0 }, map);
            }
        }
        PhotoState { chosen: Mutex::new((0, Map::new())), lib: Mutex::new((0, None)), crop: Mutex::new(crop), busy: Mutex::new(None) }
    }
}

/// Photos picked on the in-app photo review page (#photos), saved in public/img/crop-photos.json.
pub fn chosen_photos() -> Map<String, Value> {
    let a = app();
    {
        let c = a.photos.chosen.lock().unwrap();
        if c.0 > 0 && now_ms() - c.0 < 60000 {
            return c.1.clone();
        }
    }
    let txt = std::fs::read_to_string(a.cfg.public_dir.join("img").join("crop-photos.json")).unwrap_or_else(|_| EMBED_CHOSEN.to_string());
    let mut map = Map::new();
    if let Ok(Value::Object(j)) = serde_json::from_str::<Value>(&txt) {
        for (k, v) in j {
            if !k.is_empty() && k.chars().all(|c| c.is_ascii_lowercase()) && util::js_string(&v).starts_with("https://upload.wikimedia.org/") {
                map.insert(k, v);
            }
        }
    }
    *a.photos.chosen.lock().unwrap() = (now_ms(), map.clone());
    map
}

/// Photo library from your own folders: img/crops/<crop>.jpg, img/pests/<pest>.jpg, img/diseases/<disease>.jpg (+ -2, -3 … extras).
pub fn photo_library() -> Value {
    let a = app();
    {
        let l = a.photos.lib.lock().unwrap();
        if let Some(d) = &l.1 {
            if now_ms() - l.0 < if a.cfg.on_vercel { 3_600_000 } else { 5000 } {
                return d.clone();
            }
        }
    }
    static NAME: LazyLock<regex::Regex> = LazyLock::new(|| util::re(r"(?i)^([a-z][a-z0-9]*(?:-[a-z][a-z0-9]*)?)(?:-(\d+))?\.(jpe?g|png|webp)$"));
    static SP: LazyLock<regex::Regex> = LazyLock::new(|| util::re(r"[\s_]+"));
    let scan = |sub: &str| -> Vec<(String, Vec<String>)> {
        let mut out: Vec<(String, Vec<String>)> = Vec::new();
        for (f0, _) in list_dir(sub) {
            let f = SP.replace_all(&f0.to_lowercase(), "").into_owned();
            let Some(m) = NAME.captures(&f) else { continue };
            let k = m[1].to_lowercase();
            let u = format!("/img/{}/{}", sub, util::enc_component(&f0));
            match out.iter_mut().find(|(x, _)| *x == k) {
                Some((_, l)) => l.push(u),
                None => out.push((k, vec![u])),
            }
        }
        out
    };
    let to_obj = |l: Vec<(String, Vec<String>)>| -> Value { Value::Object(l.into_iter().map(|(k, v)| (k, json!(v))).collect()) };
    let crops: Map<String, Value> = scan("crops").into_iter().map(|(k, v)| (k, json!(v[0]))).collect();
    let data = json!({"crops": crops, "pests": to_obj(scan("pests")), "diseases": to_obj(scan("diseases"))});
    *a.photos.lib.lock().unwrap() = (now_ms(), Some(data.clone()));
    data
}

/// Your own photos: "Date Palm.webp", "date_palm.JPG", "date-palm.png" all mean datepalm.
pub fn own_photos() -> Map<String, Value> {
    static EXT: LazyLock<regex::Regex> = LazyLock::new(|| util::re(r"(?i)^(.+)\.(jpe?g|png|webp)$"));
    static SEP: LazyLock<regex::Regex> = LazyLock::new(|| util::re(r"[\s_\-]+"));
    let mut map = Map::new();
    for (f, size) in list_dir("crops") {
        let Some(m) = EXT.captures(&f) else { continue };
        let id = SEP.replace_all(&m[1].to_lowercase(), "").into_owned();
        if !id.is_empty() && id.chars().all(|c| c.is_ascii_lowercase()) {
            map.insert(id, json!(format!("/img/crops/{}?v={}", util::enc_component(&f), radix36(size))));
        }
    }
    map
}
pub fn radix36(mut n: u64) -> String {
    if n == 0 {
        return "0".into();
    }
    let mut s = Vec::new();
    while n > 0 {
        s.push(std::char::from_digit((n % 36) as u32, 36).unwrap());
        n /= 36;
    }
    s.iter().rev().collect()
}

async fn load_crop_imgs() {
    let a = app();
    let ids: Vec<&str> = CROP_WIKI.iter().map(|(k, _)| *k).collect();
    let conc = if a.cfg.on_vercel { 10 } else { 4 };
    let owned: Vec<String> = ids.iter().map(|s| s.to_string()).collect();
    let found: Vec<(String, String)> = futures_util::stream::StreamExt::collect(futures_util::stream::StreamExt::buffer_unordered(
        futures_util::stream::iter(owned.into_iter().map(|id| async move {
            let u = first_photo(&id).await.ok().flatten().unwrap_or_default();
            (id, u)
        })),
        conc,
    ))
    .await;
    let mut map: HashMap<String, String> = found.into_iter().filter(|(_, u)| !u.is_empty()).collect();
    let missing: Vec<(String, String)> =
        CROP_WIKI.iter().filter(|(id, _)| !map.contains_key(*id)).map(|(id, t)| (id.to_string(), t.to_string())).collect();
    if !missing.is_empty() {
        if let Ok(w) = wiki_thumbs(&missing).await {
            map.extend(w);
        }
        let alt: Vec<(String, String)> = missing
            .iter()
            .filter(|(id, _)| !map.contains_key(id))
            .filter_map(|(id, _)| CROP_WIKI_ALT.iter().find(|(k, v)| k == id && !v.is_empty()).map(|(_, v)| (id.clone(), v.to_string())))
            .collect();
        if !alt.is_empty() {
            if let Ok(w) = wiki_thumbs(&alt).await {
                map.extend(w);
            }
        }
    }
    let (n, total) = (map.len(), ids.len());
    if n > 0 {
        let at = now_ms() - if n < total { 6 * 86_400_000 } else { 0 };
        let obj: Map<String, Value> = ids.iter().filter_map(|id| map.get(*id).map(|u| (id.to_string(), json!(u)))).collect();
        *a.photos.crop.lock().unwrap() = (at, obj.clone());
        let body = json!({"at": at, "map": obj, "v": 5}).to_string();
        let file = cache_file();
        tokio::spawn(async move {
            let _ = tokio::fs::write(file, body).await;
        });
        let none: Vec<&str> = ids.iter().filter(|id| !map.contains_key(**id)).copied().collect();
        eprintln!(
            "[ankurit] Crop photos ready: {}/{}{}",
            n,
            total,
            if n < total { format!(" (no photo: {})", none.join(", ")) } else { String::new() }
        );
    }
}

/// The automatic photo map: answered from memory at once; refreshed in the background once a week.
pub async fn get_crop_imgs() -> Map<String, Value> {
    let a = app();
    let (at, map) = a.photos.crop.lock().unwrap().clone();
    let wait = {
        let mut busy = a.photos.busy.lock().unwrap();
        if now_ms().saturating_sub(at) > 7 * 86_400_000 && busy.is_none() {
            let f: Shared<BoxFuture<'static, ()>> = async {
                load_crop_imgs().await;
                *app().photos.busy.lock().unwrap() = None;
            }
            .boxed()
            .shared();
            tokio::spawn(f.clone());
            *busy = Some(f);
        }
        if !map.is_empty() {
            None
        } else {
            busy.clone()
        }
    };
    if let Some(f) = wait {
        f.await;
        return a.photos.crop.lock().unwrap().1.clone();
    }
    map
}

pub async fn photo_candidates(id: &str) -> Vec<Value> {
    let base = crop_title(id).unwrap_or(id).to_string();
    let qs = vec![(photo_query(id), 15), (format!("{} field", base), 15), (format!("{} crop farm", base), 10)];
    ranked_photos(id, &qs).await.into_iter().take(12).map(|(u, t, _)| json!({"url": u, "title": t})).collect()
}
