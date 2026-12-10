/* Ankurit — fixed facts about pesticides and fertilisers. Used to double-check every AI answer in the
   "औषध व खत तपासणी" (pesticide & fertiliser check) screen, and to still give safe answers when AI is down.

   Sources (checked Dec 2026):
   - Directorate of Plant Protection, Quarantine & Storage (PPQS): pesticides banned / refused registration / restricted (as on 31.03.2024)
   - Insecticides (Prohibition) Order 2023, S.O. 4294(E), 3 Oct 2023 (dicofol, dinocap, methomyl banned; crop limits for
     carbofuran, chlorpyrifos, dimethoate, malathion, mancozeb, monocrotophos, oxyfluorfen, quinalphos)
   - Restriction on use of Glyphosate Order 2022, S.O. 5010(E) (only pest control operators; challenged in the Delhi High Court)
   - IRAC (insecticides), FRAC (fungicides) and HRAC (herbicides) mode-of-action classification
   - PIB / Department of Fertilizers: urea ₹242 per 45 kg bag + neem coating & taxes = ₹266.50; DAP ₹1,350 per 50 kg bag
   Update these lists (in lib/agri-data.json) when the Government changes them. */
'use strict';

/* The lists themselves are in lib/agri-data.json (one file, read by both the Rust server and this Node fallback).
   [name, pattern, system, group, group name] — patterns are matched case-insensitively on lower-case text. */
const DATA = require('./agri-data.json');
function rx(s){ return s ? new RegExp(s, 'i') : null; }
const A = DATA.actives.map(function(r){ return {n: r[0], re: new RegExp(r[1], 'i'), sys: r[2], group: r[3], gname: r[4]}; });

/* Banned in India (manufacture, import and use), plus those banned for use and made only for export: name → order.
   Paraquat DICHLORIDE is allowed; only paraquat dimethyl sulphate is banned. */
const BANNED = DATA.banned;

/* Restricted use. crops: crop ids where the use is NOT allowed ('*' = every crop except those in `except`). when: only if the
   product's technical text matches. note: shown to the farmer. */
const RESTRICTED = {};
Object.keys(DATA.restricted).forEach(function(k){
  const v = DATA.restricted[k];
  RESTRICTED[k] = {crops: v.crops, except: v.except, when: rx(v.when), bannedUnless: rx(v.bannedUnless), bannedWhen: rx(v.bannedWhen), farmBan: !!v.farmBan, note: v.note};
});

/* Government-fixed retail prices (the shop may not charge more). */
const GOVT_PRICE = DATA.govt_price.map(function(g){ return {id: g.id, re: rx(g.re), not: rx(g.not), price: g.price, pack: g.pack, kg: g.kg, base: g.base, note: g.note, source: g.source, asOf: g.asOf}; });

const FERT_RE = new RegExp(DATA.fert_re, 'i');

function norm(s){ return String(s || '').toLowerCase().replace(/\s+/g, ' ').trim(); }
/* Active ingredients named in a text, each with its strength (%) when written next to it. */
function detectActives(text){
  const t = norm(text), out = [];
  A.forEach(function(a){
    const m = a.re.exec(t); if(!m) return;
    if(out.some(function(o){ return o.n === a.n; })) return;
    if(a.n === 'Permethrin' && /cypermethrin/.test(t) && !/(^|[^y])permethrin/.test(t.replace(/cypermethrin/g, ''))) return;
    const after = t.slice(m.index + m[0].length, m.index + m[0].length + 34);
    const p = after.match(/^[^+&,;]*?(\d{1,2}(?:\.\d{1,2})?)\s*(%|\s(?:w\/w|w\/v|sc|ec|wp|wg|wdg|sg|sl|od|zc|cs|gr|cg|ew|me|fs|ds|df|sp|se|ul)\b)/);
    out.push({n: a.n, pct: p ? parseFloat(p[1]) : null, sys: a.sys, group: a.group, gname: a.gname, at: m.index});
  });
  /* "Paraquat dichloride" also matches inside "paraquat dimethyl sulphate" text — keep only the more exact one */
  const names = out.map(function(o){ return o.n; });
  return out.filter(function(o){ return !(o.n === 'Paraquat dichloride' && names.indexOf('Paraquat dimethyl sulphate') > -1); })
    .sort(function(a, b){ return a.at - b.at; }).map(function(o){ delete o.at; return o; });
}
function moaOf(name){ const a = A.filter(function(x){ return x.n === name; })[0]; return a && a.group ? {system: a.sys, group: a.group, name: a.gname} : null; }

/* Legal status of a product for India, checked against the lists above. crop = Ankurit crop id (optional). */
function legalCheck(technical, cropId, lang){
  lang = lang === 'hi' || lang === 'mr' ? lang : 'en';
  const acts = detectActives(technical), t = norm(technical), out = {status: 'ok', items: []};
  acts.forEach(function(a){
    if(Object.prototype.hasOwnProperty.call(BANNED, a.n)){
      out.status = 'banned'; out.items.push({active: a.n, level: 'banned', order: BANNED[a.n]}); return;
    }
    const r = RESTRICTED[a.n]; if(!r) return;
    if(r.when && !r.when.test(t)) return;
    let level = 'restricted';
    if(r.bannedUnless && !r.bannedUnless.test(t)) level = 'banned';
    if(r.bannedWhen && r.bannedWhen.test(t)) level = 'banned';
    if(r.farmBan) level = 'banned';
    let cropBanned = false;
    if(cropId && r.crops){ cropBanned = (r.crops.indexOf('*') > -1 && (r.except || []).indexOf(cropId) < 0) || r.crops.indexOf(cropId) > -1; }
    if(level === 'banned') out.status = 'banned';
    else if(out.status !== 'banned') out.status = cropBanned ? 'crop_banned' : (out.status === 'crop_banned' ? out.status : 'restricted');
    out.items.push({active: a.n, level: level, cropBanned: cropBanned, note: r.note[lang]});
  });
  return out;
}
function govtPrice(text, lang){
  lang = lang === 'hi' || lang === 'mr' ? lang : 'en';
  const g = GOVT_PRICE.filter(function(x){ return x.re.test(text) && !(x.not && x.not.test(text)); })[0];
  return g ? {id: g.id, price: g.price, pack: g.pack, kg: g.kg, note: g.note[lang], source: g.source, asOf: g.asOf} : null;
}
function looksFertilizer(text){ return FERT_RE.test(String(text || '')) && !detectActives(text).some(function(a){ return a.sys === 'IRAC' || a.sys === 'HRAC' || (a.sys === 'FRAC' && a.n !== 'Sulphur'); }); }

module.exports = {ACTIVES: A, BANNED: BANNED, RESTRICTED: RESTRICTED, GOVT_PRICE: GOVT_PRICE, detectActives: detectActives, moaOf: moaOf, legalCheck: legalCheck, govtPrice: govtPrice, looksFertilizer: looksFertilizer, norm: norm};
