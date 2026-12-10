/* Node.js fallback function (the old server). Not used unless vercel.json sends addresses here —
   see "Going back to the Node server" in DEPLOY-VERCEL.md. */
module.exports = require('../server.js');
