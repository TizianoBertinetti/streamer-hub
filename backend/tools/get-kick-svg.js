const axios = require('axios');
const fs = require('fs');

const scripts = [
  'https://assets.kick.com/main/_next/static/chunks/0ggqqe3hfkse-.js',
  'https://assets.kick.com/main/_next/static/chunks/2wxuhnm2839-s.js',
  'https://assets.kick.com/main/_next/static/chunks/2te6t0hd-cbhe.js',
  'https://assets.kick.com/main/_next/static/chunks/3b8tp-0wbrbyr.js',
  'https://assets.kick.com/main/_next/static/chunks/turbopack-2479-ddfzsc1p.js',
  'https://assets.kick.com/main/_next/static/chunks/11y5x-f_iv1v-.js',
  'https://assets.kick.com/main/_next/static/chunks/3twyz2jm_vu4q.js',
  'https://assets.kick.com/main/_next/static/chunks/1379sed0d_5_r.js',
  'https://assets.kick.com/main/_next/static/chunks/1s7nlc9xyxqc2.js',
  'https://assets.kick.com/main/_next/static/chunks/1w1gl5fhlu9zi.js',
  'https://assets.kick.com/main/_next/static/chunks/0f_2pq5su4tp7.js',
  'https://assets.kick.com/main/_next/static/chunks/2wnjhvgdk37ko.js',
  'https://assets.kick.com/main/_next/static/chunks/1k6k329htbl_e.js',
  'https://assets.kick.com/main/_next/static/chunks/0ibv59q923r5e.js',
  'https://assets.kick.com/main/_next/static/chunks/29ogwk2hsrfv0.js',
  'https://assets.kick.com/main/_next/static/chunks/2scpjou1oje97.js',
  'https://assets.kick.com/main/_next/static/chunks/2u3h1j40obery.js',
  'https://assets.kick.com/main/_next/static/chunks/374hwj-j7b-59.js',
  'https://assets.kick.com/main/_next/static/chunks/3er52itzk7rwk.js',
  'https://assets.kick.com/main/_next/static/chunks/3tgptqzwjyqub.js',
  'https://assets.kick.com/main/_next/static/chunks/286apwh8_c5jh.js',
  'https://assets.kick.com/main/_next/static/chunks/15xcg8y6ce1y0.js',
  'https://assets.kick.com/main/_next/static/chunks/04oxo29nq-n6s.js',
  'https://assets.kick.com/main/_next/static/chunks/1pk-wv8f9uxx_.js',
  'https://assets.kick.com/main/_next/static/chunks/3ttodvp9jmto0.js',
  'https://assets.kick.com/main/_next/static/chunks/2criec39b15o8.js',
  'https://assets.kick.com/main/_next/static/chunks/424m600ee2fys.js',
  'https://assets.kick.com/main/_next/static/chunks/32ecngx0aagcz.js',
  'https://assets.kick.com/main/_next/static/chunks/25o_2ial5_skn.js',
  'https://assets.kick.com/main/_next/static/chunks/272pi_09fc-sn.js',
  'https://assets.kick.com/main/_next/static/chunks/43pk5t_fld4et.js',
  'https://assets.kick.com/main/_next/static/chunks/2t3kdh3fu66tw.js',
  'https://assets.kick.com/main/_next/static/chunks/3l95hl836tb07.js',
  'https://assets.kick.com/main/_next/static/chunks/3x9oenni244b3.js',
  'https://assets.kick.com/main/_next/static/chunks/1w9clb1epyv8y.js',
  'https://assets.kick.com/main/_next/static/chunks/3-t5rf0v5qzcy.js',
  'https://assets.kick.com/main/_next/static/chunks/2f0b4vvb0yikf.js',
  'https://assets.kick.com/main/_next/static/chunks/2b_q_a-6-ig1m.js',
  'https://assets.kick.com/main/_next/static/chunks/035pp3rt5mlru.js',
  'https://assets.kick.com/main/_next/static/chunks/0n-byq-2majn3.js',
  'https://assets.kick.com/main/_next/static/chunks/3_jd9ekpu-8w2.js',
  'https://assets.kick.com/main/_next/static/chunks/3syf-0x6hc03b.js',
  'https://assets.kick.com/main/_next/static/chunks/01_u-z7rzsvsf.js',
  'https://assets.kick.com/main/_next/static/chunks/1p686srxaic-_.js',
  'https://assets.kick.com/main/_next/static/chunks/2p0ln_4hnlcne.js',
  'https://assets.kick.com/main/_next/static/chunks/314zbkxssvjv_.js',
  'https://assets.kick.com/main/_next/static/chunks/1kab-dcdqd4e4.js',
  'https://assets.kick.com/main/_next/static/chunks/1-iibq7m80n32.js',
  'https://assets.kick.com/main/_next/static/chunks/3bog6011acyrs.js',
  'https://assets.kick.com/main/_next/static/chunks/170mjvujzkl7o.js',
  'https://assets.kick.com/main/_next/static/chunks/0nx36axkohdb7.js',
  'https://assets.kick.com/main/_next/static/chunks/20ki7yi5prfij.js',
  'https://assets.kick.com/main/_next/static/chunks/3ryf1ddx49el9.js',
  'https://assets.kick.com/main/_next/static/chunks/20ndhcz4ag2q7.js',
  'https://assets.kick.com/main/_next/static/chunks/381mz1uut3nor.js',
  'https://assets.kick.com/main/_next/static/chunks/41maqjpq8eaap.js',
  'https://assets.kick.com/main/_next/static/chunks/44spn46w7wh43.js',
  'https://assets.kick.com/main/_next/static/chunks/02dl-qt59k7o4.js',
  'https://assets.kick.com/main/_next/static/chunks/35jufzah3atjk.js',
  'https://assets.kick.com/main/_next/static/chunks/11jqx-0gapetz.js',
  'https://assets.kick.com/main/_next/static/chunks/3a4jwa3tu_o1e.js',
  'https://assets.kick.com/main/_next/static/chunks/276acnsotgw09.js',
  'https://assets.kick.com/main/_next/static/chunks/035ttkbn01o50.js',
  'https://assets.kick.com/main/_next/static/chunks/0y_qx7t5pmd1b.js',
  'https://assets.kick.com/main/_next/static/chunks/1c9f-v1nawpxt.js',
  'https://assets.kick.com/main/_next/static/chunks/0cz1d0mv5g_q7.js',
  'https://assets.kick.com/main/_next/static/chunks/403pi3b-slkm8.js'
];

async function run() {
    for (let s of scripts) {
        try {
            const res = await axios.get(s, { headers: { 'User-Agent': 'Mozilla/5.0' } });
            // Extract anything that looks like an SVG path or the word 'moderator'
            if (res.data.includes('moderator') && res.data.includes('d=')) {
                console.log('FOUND IN', s);
                // Extract 500 chars around 'moderator'
                const idx = res.data.indexOf('moderator');
                console.log(res.data.substring(idx - 200, idx + 400));
            }
        } catch (e) { }
    }
}
run();
