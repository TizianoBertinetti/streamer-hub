const axios = require('axios');
axios.get('https://kick.com', { headers: { 'User-Agent': 'Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/115.0.0.0 Safari/537.36' } })
  .then(r => {
      const scripts = [];
      const regex = /<script\s+[^>]*src="([^"]+)"[^>]*>/gi;
      let m;
      while ((m = regex.exec(r.data)) !== null) {
          scripts.push(m[1]);
      }
      console.log(scripts);
  }).catch(e => console.log('Error:', e.message));
