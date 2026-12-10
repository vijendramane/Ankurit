#!/usr/bin/env node
/* Sets the app version everywhere it appears, so a release never ships half-updated:
     node tools/set-version.js 9.1.1
   - package.json and Cargo.toml "version"
   - public/index.html  ?v=<version> on the css/js links (browsers fetch the new files)
   - public/sw.js       V = 'ankurit-v<version>' and its FILES list (phones install the new offline copy)
   Run it whenever anything in public/ changes (see the note at the top of public/sw.js). */
'use strict';
const fs = require('fs'), path = require('path');
const ver = process.argv[2];
if (!/^\d+\.\d+\.\d+$/.test(ver || '')) { console.error('usage: node tools/set-version.js <major.minor.patch>'); process.exit(2); }
const root = path.join(__dirname, '..');
function edit(rel, fn) {
  const p = path.join(root, rel), before = fs.readFileSync(p, 'utf8'), after = fn(before);
  if (after === before) { console.log('unchanged  ' + rel); return; }
  fs.writeFileSync(p, after); console.log('updated    ' + rel);
}
edit('package.json', s => s.replace(/("version"\s*:\s*")[^"]+(")/, '$1' + ver + '$2'));
edit('Cargo.toml', s => s.replace(/^(version\s*=\s*")[^"]+(")/m, '$1' + ver + '$2'));
edit('public/index.html', s => s.replace(/\?v=\d+\.\d+\.\d+/g, '?v=' + ver));
edit('public/sw.js', s => s.replace(/(var V = 'ankurit-v)\d+\.\d+\.\d+(')/, '$1' + ver + '$2').replace(/\?v=\d+\.\d+\.\d+/g, '?v=' + ver));
const sw = fs.readFileSync(path.join(root, 'public/sw.js'), 'utf8'), html = fs.readFileSync(path.join(root, 'public/index.html'), 'utf8');
const n = (html.match(new RegExp('\\?v=' + ver.replace(/\./g, '\\.'), 'g')) || []).length;
if (!sw.includes("'ankurit-v" + ver + "'") || n < 5) { console.error('check failed: sw.js or index.html not updated (' + n + ' links)'); process.exit(1); }
console.log('version ' + ver + ' set (' + n + ' asset links). Cargo.lock updates on the next cargo build.');
