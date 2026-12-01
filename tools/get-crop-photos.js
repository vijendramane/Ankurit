#!/usr/bin/env node
/* =====================================================================
   Ankurit — download a sharp, real field photo for every crop
   ---------------------------------------------------------------------
   Run on your own computer (needs internet + Node 18 or newer, nothing to install):

       node tools/get-crop-photos.js              only crops that have no photo yet
       node tools/get-crop-photos.js onion,tur    just these crops (replaces their photo)
       node tools/get-crop-photos.js --all        every crop (keeps your own photos)
       node tools/get-crop-photos.js --all --force   every crop, replaces everything
       node tools/get-crop-photos.js --dry        only show what it would pick

   It uses the same photo picker as the app (wide, sharp, real plant-in-field photos
   from Wikimedia Commons; no food, seeds, market stalls, drawings or tiny files),
   saves 1280 px JPEGs to public/img/crops/<crop>.jpg, writes public/img/crops/CREDITS.csv
   (photographer + licence, for attribution) and photo-review.html so you can look
   at all of them at once. Don't like one? Delete that file and run again with the
   crop name, or put your own photo with the same name — your photo always wins.
   ===================================================================== */
'use strict';
const fs = require('fs'), path = require('path');
const ROOT = path.join(__dirname, '..');
const {CROP_WIKI, rankedPhotos, photoQuery, PUBLIC_DIR} = require(path.join(ROOT, 'server.js')).photoTools;

const args = process.argv.slice(2);
const flag = function(f){ return args.indexOf(f) > -1; };
const named = args.filter(function(a){ return a[0] !== '-'; }).join(',').split(',').map(function(s){ return s.trim().toLowerCase(); }).filter(Boolean);
const ALL = flag('--all'), FORCE = (flag('--force') && ALL) || named.length > 0, DRY = flag('--dry');
const DIR = path.join(PUBLIC_DIR, 'img', 'crops');
const UA = 'AnkuritCropPhotos/1.0 (farm app; https://github.com/vijendramane/Ankurit)';
const sleep = function(ms){ return new Promise(function(r){ setTimeout(r, ms); }); };

function existing(id){
  /* any of these names already count as the crop's photo */
  try{ return fs.readdirSync(DIR).find(function(f){ const m = f.match(/^(.+)\.(jpe?g|png|webp)$/i); return m && m[1].toLowerCase().replace(/[\s_\-]+/g, '') === id; }) || ''; }catch(e){ return ''; }
}
async function download(url, file){
  for(let attempt = 1; attempt <= 4; attempt++){
    try{
      const r = await fetch(url, {headers: {'User-Agent': UA}, signal: AbortSignal.timeout(30000)});
      if(r.status === 429 || r.status >= 500){ await sleep(4000 * attempt); continue; }   /* Wikimedia asks us to slow down */
      if(!r.ok) throw new Error('HTTP ' + r.status);
      const type = r.headers.get('content-type') || '';
      if(!/image\/jpe?g/.test(type)) throw new Error('not a JPEG (' + type + ')');
      const buf = Buffer.from(await r.arrayBuffer());
      if(buf.length < 15000) throw new Error('file too small');
      fs.writeFileSync(file + '.part', buf); fs.renameSync(file + '.part', file);        /* never leave half a photo */
      return buf.length;
    }catch(e){ if(attempt === 4) throw e; await sleep(2000 * attempt); }
  }
  throw new Error('gave up');
}
function csvCell(s){ s = String(s == null ? '' : s); return /[",\n]/.test(s) ? '"' + s.replace(/"/g, '""') + '"' : s; }
function htmlEsc(s){ return String(s == null ? '' : s).replace(/[&<>"]/g, function(c){ return {'&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;'}[c]; }); }

(async function main(){
  const unknown = named.filter(function(id){ return !CROP_WIKI[id]; });
  if(unknown.length){ console.log('Unknown crop name(s): ' + unknown.join(', ') + '\nKnown names: ' + Object.keys(CROP_WIKI).join(', ')); process.exit(1); }
  fs.mkdirSync(DIR, {recursive: true});
  /* default: crops with no photo. --all: also refresh photos this tool downloaded before (your own photos are kept). --force: everything. */
  const fromTool = {}; try{ fs.readFileSync(path.join(DIR, 'CREDITS.csv'), 'utf8').split('\n').slice(1).forEach(function(l){ if(l) fromTool[l.split(',')[0]] = 1; }); }catch(e){}
  const ids = named.length ? named : Object.keys(CROP_WIKI).filter(function(id){ return FORCE || !existing(id) || (ALL && fromTool[id]); });
  if(!ids.length){ console.log('Every crop already has a photo. Use --all to refresh downloaded ones, --all --force to replace all, or name crops: node tools/get-crop-photos.js onion,tur'); process.exit(0); }
  console.log((DRY ? 'Checking ' : 'Getting photos for ') + ids.length + ' crop(s)…\n');

  const creditsFile = path.join(DIR, 'CREDITS.csv'), credits = {};
  try{ fs.readFileSync(creditsFile, 'utf8').split('\n').slice(1).forEach(function(l){ const id = l.split(',')[0]; if(id) credits[id] = l; }); }catch(e){}
  const done = [], failed = [];
  for(const id of ids){
    const q = photoQuery(id);
    let list = [];
    try{ list = await rankedPhotos(id, [{q: q + ' incategory:"Quality images"', n: 12, qi: true}, {q: q, n: 20}, {q: (CROP_WIKI[id] || id) + ' field', n: 15}], true); }catch(e){}
    const best = list.filter(function(p){ return p.score >= 1 && (/^https:\/\/upload\.wikimedia\.org\//.test(p.url) || !!process.env.COMMONS_BASE_URL); })[0];
    if(!best){ failed.push(id); console.log('  ✗ ' + id.padEnd(14) + 'no good photo found — add your own: public/img/crops/' + id + '.jpg'); continue; }
    if(DRY){ done.push({id: id, p: best, file: ''}); console.log('  · ' + id.padEnd(14) + best.title + '  (' + best.w + '×' + best.h + ', score ' + best.score + ')'); continue; }
    const old = existing(id), file = path.join(DIR, id + '.jpg');
    try{
      const size = await download(best.url, file);
      if(old && old !== id + '.jpg' && FORCE) try{ fs.unlinkSync(path.join(DIR, old)); }catch(e){}   /* one photo per crop */
      credits[id] = [id, best.file, 'https://commons.wikimedia.org/wiki/' + encodeURI(best.file.replace(/ /g, '_')), best.artist, best.license].map(csvCell).join(',');
      done.push({id: id, p: best, file: id + '.jpg'});
      console.log('  ✓ ' + id.padEnd(14) + Math.round(size / 1024) + ' KB  ' + best.title);
    }catch(e){ failed.push(id); console.log('  ✗ ' + id.padEnd(14) + 'download failed (' + e.message + ') — run again later'); }
    await sleep(1200);                                                                    /* be polite to Wikimedia */
  }
  if(!DRY){
    fs.writeFileSync(creditsFile, 'crop,file,page,author,license\n' + Object.keys(credits).sort().map(function(k){ return credits[k]; }).join('\n') + '\n');
    /* one page to review every crop photo */
    const all = Object.keys(CROP_WIKI).map(function(id){ const f = existing(id); return '<figure><div>' + (f ? '<img loading="lazy" src="public/img/crops/' + encodeURIComponent(f) + '">' : '<span>no photo</span>') + '</div><figcaption><b>' + id + '</b>' + (f ? ' · ' + htmlEsc(f) : '') + '</figcaption></figure>'; }).join('');
    fs.writeFileSync(path.join(ROOT, 'photo-review.html'), '<!doctype html><meta charset="utf-8"><title>Ankurit crop photos</title><style>body{font:14px system-ui;margin:16px;background:#f4f7f2}h1{font-size:18px}main{display:grid;grid-template-columns:repeat(auto-fill,minmax(220px,1fr));gap:12px}figure{margin:0;background:#fff;border-radius:10px;overflow:hidden;box-shadow:0 1px 3px #0002}figure div{aspect-ratio:16/10;background:#dde5d8;display:flex;align-items:center;justify-content:center}img{width:100%;height:100%;object-fit:cover}figcaption{padding:6px 8px;font-size:12px;color:#334}</style><h1>Ankurit crop photos — delete any you don\'t like and run the tool again with that crop name</h1><main>' + all + '</main>');
  }
  console.log('\nDone: ' + done.length + ' ok' + (failed.length ? ', ' + failed.length + ' need attention: ' + failed.join(', ') : '') + '.');
  if(!DRY && done.length) console.log('Open photo-review.html to look at them. Then: git add public/img/crops && git commit -m "crop photos" && git push');
  process.exit(failed.length && !done.length ? 1 : 0);
})();
