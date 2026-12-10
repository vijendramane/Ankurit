/* Writes tests/golden.json: answers of the Node helpers (lib/agri-inputs.js, lib/prices.js) for many inputs.
   `cargo test` checks that the Rust server gives exactly the same answers.   Run:  node tools/make-golden.js */
'use strict';
process.env.PRICE_STORES = '';
const fs = require('fs'), path = require('path');
const A = require('../lib/agri-inputs.js'), P = require('../lib/prices.js');
const J = function(x){ return JSON.parse(JSON.stringify(x === undefined ? null : x)); };

/* ---- pesticide / fertiliser facts ---- */
const texts = ['Coragen chlorantraniliprole 18.5% SC', 'cypermethrin 10% ec', 'permethrin 25 ec', 'cypermethrin 25% + permethrin', 'Paraquat dichloride 24% SL', 'paraquat dimethyl sulphate',
  'Monocrotophos 36% SL', 'monocrotophos 15 sg', 'Carbofuran 3% CG', 'carbofuran 3g', 'Carbofuran 50% SP', 'Endosulfan 35 EC', 'glyphosate 41% SL', 'Urea 46% N', 'DAP 18:46:0', 'nano urea', 'Nano DAP liquid',
  '19-19-19 water soluble', 'Emamectin benzoate 5% SG + lufenuron', 'mancozeb 75 wp', 'dimethoate 30 ec', 'Cypermethrin 3% smoke generator', 'trifluralin 48 ec', 'युरिया', 'डीएपी खत', 'यूरिया 45 किलो',
  'Saaf carbendazim 12% + mancozeb 63% WP', 'chlorpyrifos 50% + cypermethrin 5% EC', 'sulphur 80 wdg', 'ammonium sulphate', 'vermicompost', 'fenitrothion', 'Aluminium phosphide 56%', 'captafol 80 wp',
  'Imidacloprid 17.8 SL', 'thiamethoxam 25% wg', 'Fipronil 5% SC', 'Spinosad 45 SC', 'Abamectin 1.9 EC', 'Azoxystrobin 23% SC', 'Hexaconazole 5% EC', 'Tebuconazole 25.9% EC', 'Copper oxychloride 50 WP',
  'Metribuzin 70 WP', 'Atrazine 50 WP', 'Pendimethalin 30 EC', '2,4-D amine salt 58%', 'Glufosinate ammonium 13.5% SL', 'Malathion 50 EC', 'Quinalphos 25 EC', 'Oxyfluorfen 23.5 EC', 'phorate 10 g',
  'Triazophos 40 EC', 'Methyl parathion 50 EC', 'Lambda-cyhalothrin 4.9 CS', 'Ampligo Chlorantraniliprole 9.3% + Lambda-cyhalothrin 4.6% ZC', 'Ferterra Chlorantraniliprole 0.4% GR', 'Neem oil 1500 ppm',
  'Potash MOP 60%', 'SSP single super phosphate', 'Calcium nitrate', 'Zinc sulphate 21%', 'Boron 20%', 'Humic acid', 'Seaweed extract', 'Rhizobium biofertilizer', 'Gibberellic acid 0.001% L', '', '   ', 'xyz'];
A.ACTIVES.forEach(function(a, i){ if(i % 3 === 0) texts.push(a.n + ' ' + (5 + i % 40) + '% ' + ['EC', 'SC', 'WP', 'WG', 'SL'][i % 5]); });
const crops = ['', 'tomato', 'wheat', 'jowar', 'ber', 'guava', 'potato', 'onion'];
const agri = [];
texts.forEach(function(t, i){
  const crop = crops[i % crops.length], lang = ['en', 'mr', 'hi'][i % 3];
  agri.push({text: t, crop: crop, lang: lang, detect: J(A.detectActives(t)), legal: J(A.legalCheck(t, crop, lang)), govt: J(A.govtPrice(t, lang)), fert: A.looksFertilizer(t)});
});

/* ---- prices: packs, brand words, matching, reading pages ---- */
const packIn = ['150 ml', 'Coragen 1 Ltr', '500 gms', '30 ml × 5', '30ml x 10', 'Katyayani 60ml Chakraveer (Pack of 8)', '1600 gms (pack of 800 gms × 2)', '500 ml (pack of 250 ml × 2)', 'Urea 46% N 45 kg bag',
  'Chlorantraniliprole 18.5% SC - 60 ml', 'Gibberellic Acid 0.001% L 1 L', 'NPK 19:19:19 1 kg', 'Emamectin 5 SG 100 gm', '2.5 litre', '1,000 ml', 'Default Title', '18.5% SC', '250 ML', '1 kg x 2', '5 Litre Can',
  '100 grams', '25 KG', 'Pack of 3 - 100 ml', '0.5 l', '1.5 kgs', '10 lt', '200 millilitre', '2 kilograms', '1,00,000 ml', '30 ml * 4', '45kg', 'Coragen 60ml', '60 ml (Pack of 8)', '1000ml'];
const packs = packIn.map(function(s){ return {in: s, out: J(P.parsePack(s))}; });
const tokIn = ['Coragen', 'FMC Coragen Insecticide', 'Katyayani Chakraveer 150 ml', 'Mahadhan 19:19:19', 'IFFCO Neem Coated Urea', 'Bayer Confidor Imidacloprid 17.8 SL', 'Dhanuka Areva', 'UPL Saaf', 'युरिया खत', 'Tata Rallis Takumi 20 WG', 'the new original Coragen bottle', 'Syngenta Amistar Top'];
const tokens = tokIn.map(function(s){ return {in: s, out: P.brandTokens(s)}; });
const wantIn = [['Coragen', 'Chlorantraniliprole 18.5% SC', 'pesticide'], ['Coragen', '', 'pesticide'], ['Chlorantraniliprole 18.5% SC', '', 'pesticide'], ['Urea', '', 'fertilizer'], ['Mahadhan 19:19:19', '', 'fertilizer'],
  ['DAP', '', 'pesticide'], ['Saaf', 'Carbendazim 12% + Mancozeb 63% WP', 'pesticide'], ['Nano Urea', '', 'fertilizer'], ['Confidor', 'Imidacloprid 17.8% SL', 'pesticide'], ['IFFCO Urea', '', 'pesticide']];
const want = wantIn.map(function(w){ const x = P.buildWant(w[0], w[1], w[2]); return {q: w[0], tech: w[1], kind: w[2], out: J({tokens: x.tokens, actives: x.actives, fert: x.fert, grade: x.grade})}; });
const matchIn = [
  [0, 'FMC Coragen Insecticide 150 ml', ''], [0, 'Katyayani Chakraveer', 'Technical Content - Chlorantraniliprole 18.5% SC - Blue Molecule'], [0, 'Ferterra Chlorantraniliprole 0.4% GR', ''],
  [0, 'Coragen Chlorantraniliprole 0.4% GR', ''], [0, 'Ampligo Chlorantraniliprole 9.3% + Lambda-cyhalothrin 4.6% ZC', ''], [0, 'Hybrid Tomato Seeds 10 g', ''], [1, 'Katyayani Chakraveer', 'Similar: FMC Coragen'],
  [2, 'Dupont Coragen', 'Composition: Chlorantraniliprole 18.5% w/w SC'], [3, 'IFFCO Neem Coated Urea 45 kg', ''], [3, 'Urea Phosphate 17:44:0 1 kg', ''], [4, 'Mahadhan 19:19:19 Water Soluble 1 kg', ''],
  [4, 'Coromandel 19-19-19 1 kg', ''], [4, 'Mahadhan 0:52:34 1 kg', ''], [6, 'UPL Saaf Fungicide 500 g', ''], [6, 'Sprint carbendazim 12% + mancozeb 63% WP', ''], [8, 'Bayer Confidor 100 ml', 'Imidacloprid 17.8% SL'],
  [8, 'Tatamida Imidacloprid 17.8 SL', ''], [9, 'IFFCO Nano Urea liquid', ''], [9, 'IFFCO Urea 45 kg', '']];
const match = matchIn.map(function(m){ const w = wantIn[m[0]]; return {name: m[1], desc: m[2], want: w, out: P.matchKind(m[1], m[2], P.buildWant(w[0], w[1], w[2])) || null}; });
const Wc = ['Coragen', 'Chlorantraniliprole 18.5% SC', 'pesticide'], Wu = ['Urea', '', 'fertilizer'];
const pages = [
  ['<html><head><title>x</title><script type="application/ld+json">' + JSON.stringify({'@type': 'Product', name: 'FMC Coragen 150 ml', offers: {'@type': 'Offer', price: '459.00', priceCurrency: 'INR', availability: 'https://schema.org/InStock'}}) + '</script></head><body>MRP ₹520 <b>₹459</b></body></html>', Wc, null],
  ['<script type="application/ld+json">' + JSON.stringify({'@type': 'Product', name: 'Coragen 150 ml', offers: {'@type': 'Offer', priceCurrency: 'INR', priceSpecification: [{'@type': 'UnitPriceSpecification', price: 520, priceType: 'https://schema.org/ListPrice'}, {'@type': 'UnitPriceSpecification', price: 449}]}}) + '</script>', Wc, null],
  ['<script type="application/ld+json">' + JSON.stringify({'@type': 'Product', name: 'Coragen 150 ml', offers: {'@type': 'Offer', price: 520, priceCurrency: 'INR'}}) + '</script><div class="price">₹ 459</div><del>₹520</del>', Wc, {price: 459, mrp: 520}],
  ['<script type="application/ld+json">' + JSON.stringify({'@type': 'Product', name: 'Coragen 150 ml', offers: {'@type': 'Offer', price: 520, priceCurrency: 'INR'}}) + '</script><div class="price">₹ 459</div><del>₹520</del>', Wc, {price: 399, mrp: 520}],
  ['<script type="application/ld+json">' + JSON.stringify({'@type': 'Product', name: 'Coragen', offers: {price: 12, priceCurrency: 'USD'}}) + '</script>', Wc, null],
  ['<script type="application/ld+json">' + JSON.stringify([{'@type': 'Product', name: 'Katyayani Chakraveer 150 ml', description: 'Chlorantraniliprole 18.5% SC', offers: {price: 669, priceCurrency: 'INR'}}, {'@type': 'Product', name: 'Hybrid Tomato Seeds', offers: {price: 99, priceCurrency: 'INR'}}]) + '</script>', Wc, null],
  ['<script type="application/ld+json">' + JSON.stringify({'@context': 'https://schema.org', '@graph': [{'@type': 'ProductGroup', name: 'Coragen Insecticide', hasVariant: [{'@type': 'Product', name: 'Coragen 60 ml', offers: {'@type': 'Offer', price: 219, priceCurrency: 'INR', availability: 'OutOfStock'}}, {'@type': 'Product', name: 'Coragen 150 ml', offers: [{'@type': 'Offer', name: '150 ml', price: '₹ 445', priceCurrency: 'INR'}]}]}]}) + '</script>', Wc, null],
  ['<script type="application/ld+json">' + JSON.stringify({'@type': 'Product', name: 'Coragen', offers: {'@type': 'AggregateOffer', lowPrice: '410', highPrice: '900', priceCurrency: 'INR'}}) + '</script>', Wc, null],
  ['<meta property="og:title" content="Coragen 150ml"><meta property="product:price:amount" content="520"><meta property="product:sale_price:amount" content="470"><meta property="product:price:currency" content="INR">', Wc, null],
  ['<meta property="og:title" content="Coragen 150ml"><meta property="og:price:amount" content="1,250.00"><meta property="og:availability" content="out of stock">', Wc, null],
  ['<div itemscope itemtype="https://schema.org/Product"><span itemprop="name">FMC Coragen 18.5% SC 300 ml</span><div itemprop="offers" itemscope><meta itemprop="price" content="869"></div></div>', Wc, null],
  ['<div itemscope><h1 itemprop="name">Coragen &amp; more 60 ml</h1><span itemprop="price">₹ 1,005.50</span></div>', Wc, null],
  ['<script id="__NEXT_DATA__" type="application/json">' + JSON.stringify({props: {pageProps: {product: {title: 'FMC Coragen Insecticide', description: 'Chlorantraniliprole 18.5% SC', variants: [{title: '60 ml', mrp: 250, selling_price: 219}, {title: '150 ml', mrp: 520, selling_price: 445}]}, related: [{title: 'Tomato seeds', price: 50}]}}}) + '</script>', Wc, null],
  ['<script id="__NEXT_DATA__" type="application/json">' + JSON.stringify({props: {pageProps: {data: {name: 'Coragen 150 ml', price: '445', compare_at_price: '520', available: true}}}}) + '</script>', Wc, null],
  ['<html><title>Coragen 150 ml</title><body><p>MRP ₹ 520 Inclusive of all taxes</p></body></html>', Wc, {price: 520, mrp: 0}],
  ['<html><title>Coragen 150 ml</title><body><span class="sp">₹ 1,005</span> <span class="mrp">MRP ₹1,180</span></body></html>', Wc, {price: 1005, mrp: 1180, title: 'Coragen 150 ml'}],
  ['<html><title>Coragen 150 ml</title><body><span class="sp">₹ 1,005</span> <span class="mrp">MRP ₹1,180</span></body></html>', Wc, {price: 1180, mrp: 0}],
  ['<html><title>IFFCO Neem Coated Urea 45 kg</title><script type="application/ld+json">' + JSON.stringify({'@type': 'Product', name: 'IFFCO Urea 45 kg bag', offers: [{'@type': 'Offer', price: 266.5, priceCurrency: 'INR'}]}) + '</script></html>', Wu, null],
  ['<html><head><meta name="description" content="Buy Coragen online &#8377; best price"><title>Coragen | Shop</title></head><body><h1>Coragen</h1></body></html>', Wc, null]];
const extract = pages.map(function(p){
  const e = P.extract(p[0], P.buildWant(p[1][0], p[1][1], p[1][2]), p[2]);
  return {html: p[0], want: p[1], ai: p[2], out: J({name: e.name, desc: e.desc, method: e.method, offers: e.offers.map(function(o){ return {name: o.name, price: o.price, mrp: isNaN(o.mrp) ? null : o.mrp, avail: o.avail === undefined ? null : o.avail}; })})};
});
const seenIn = [['<b>₹459</b>', 459], ['MRP: ₹459', 459], ['<del>₹ 459</del>', 459], ['₹14590', 459], ['Rs. 1,35,000', 135000], ['₹ 266.50', 266.5], ['<span class="price">Rs.<b>445</b></span>', 445], ['price 445', 445], ['&#8377; 1,350', 1350], ['₹ 1,350.00', 1350], ['regular price ₹ 520', 520], ['₹ 520.5', 520.5]];
const seen = seenIn.map(function(s){ return {html: s[0], price: s[1], out: P.seenAsPrice(s[0], s[1])}; });
const priv = ['127.0.0.1', '10.1.2.3', '172.20.0.1', '192.168.1.1', '169.254.169.254', '100.64.0.1', '0.0.0.0', '::1', 'fd00::1', 'fe80::1', '::ffff:127.0.0.1', '::ffff:10.0.0.1', '224.0.0.1', '8.8.8.8', '104.18.2.3', '2606:4700::1111', '::ffff:8.8.8.8', '198.18.0.1', '203.0.113.5', '2001:db8::1'].map(function(ip){ return {ip: ip, out: P.privateIp(ip)}; });
const urls = ['http://example.com/x', 'https://127.0.0.1/', 'https://[::1]/', 'https://localhost/', 'https://metadata.google.internal/', 'https://example.com:8443/', 'https://user:pw@example.com/', 'ftp://example.com/', 'https://intranet/',
  'https://www.bighaat.com/products/coragen', 'https://example.com:443/a', 'https://shop.home/x', 'https://0x7f.1/'].map(function(u){ return {url: u, out: P.urlAllowed(u)}; });
const aioffers = ['```json\n{"offers":[{"store":"A","url":"https://a.in/p","price":"₹1,005","mrp":1180},{"url":"javascript:x","price":1}]}\n```', 'no json here', '{"offers":[{"url":"https://b.in/x?y=1","title":"T","pack":"150 ml","price":445,"in_stock":false}]}']
  .map(function(t){ return {text: t, out: J(P.aiOffersFrom(t).map(function(o){ return {store: o.store, url: o.url, title: o.title, pack: o.pack, price: isNaN(o.price) ? null : o.price, mrp: isNaN(o.mrp) ? null : o.mrp}; }))}; });

const out = {_about: 'Made by tools/make-golden.js from the Node helpers; checked by `cargo test` (tests/golden.rs).', agri: agri, packs: packs, tokens: tokens, want: want, match: match, extract: extract, seen: seen, private: priv, urls: urls, aioffers: aioffers};
/* one test case per line, so a change shows up clearly in git */
const text = '{\n' + Object.keys(out).map(function(k){ const v = out[k]; return JSON.stringify(k) + ': ' + (Array.isArray(v) ? '[\n' + v.map(function(x){ return JSON.stringify(x); }).join(',\n') + '\n]' : JSON.stringify(v)); }).join(',\n') + '\n}\n';
JSON.parse(text);
fs.writeFileSync(path.join(__dirname, '..', 'tests', 'golden.json'), text);
console.log('golden: agri ' + agri.length + ', packs ' + packs.length + ', match ' + match.length + ', extract ' + extract.length);
