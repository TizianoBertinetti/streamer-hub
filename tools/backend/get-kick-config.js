// Uso: node tools/backend/get-kick-config.js <canal>
const path = require('path');
module.paths.push(path.join(__dirname, '..', '..', 'backend', 'node_modules'));

const axios = require('axios');
const channel = process.argv[2];
if (!channel) {
    console.log('Uso: node tools/backend/get-kick-config.js <canal>');
    process.exit(1);
}
axios.get(`https://kick.com/${encodeURIComponent(channel)}`, { headers: { 'User-Agent': 'Mozilla/5.0 (Windows NT 10.0; Win64; x64) Chrome/115.0.0.0' } })
  .then(r => {
      let html = r.data;
      console.log("Pusher key match:", html.match(/pusher[A-Za-z0-9_]*["']?\s*:\s*["']([^"']+)["']/g));
      console.log("Cluster match:", html.match(/cluster["']?\s*:\s*["']([^"']+)["']/g));
      console.log("Websocket URL:", html.match(/wss:\/\/[^"']+/g));
  });
