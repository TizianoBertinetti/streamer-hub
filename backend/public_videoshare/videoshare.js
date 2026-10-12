// Reproductor de VideoShare (fuente de navegador para OBS).
// ?preview=1 -> vista previa silenciada que usa la app de escritorio.
// La app decide cuánto se reproduce cada video (limit, en segundos; 0 = entero) y desde dónde
// (start); acá se controla el corte porque es la página la que sabe en qué segundo va.
const isPreview = new URLSearchParams(location.search).has('preview');
const socket = io();
const stage = document.getElementById('stage');
const tag = document.getElementById('tag');
const tagUser = document.getElementById('tag-user');
const tagTitle = document.getElementById('tag-title');
const idleHtml = stage.innerHTML;
const FADE_SECONDS = 2;

let ytPlayer = null;
let ytApiReady = false;
let ttFrame = null;
let pending = null;
let current = null;
let volume = 100;
let fallbackTimer = null;
let watchTimer = null;
let tagTimer = null;

if (isPreview) document.body.classList.add('preview');

// --- YouTube IFrame API ---
const ytScript = document.createElement('script');
ytScript.src = 'https://www.youtube.com/iframe_api';
document.head.appendChild(ytScript);
window.onYouTubeIframeAPIReady = () => {
    ytApiReady = true;
    if (pending) { const v = pending; pending = null; play(v); }
};

function clearStage() {
    if (ytPlayer) { try { ytPlayer.destroy(); } catch (e) {} ytPlayer = null; }
    clearTimeout(fallbackTimer);
    clearInterval(watchTimer);
    clearTimeout(tagTimer);
    stage.innerHTML = idleHtml;
    stage.className = '';
    tag.classList.remove('show');
    ttFrame = null;
    current = null;
    pending = null;
}

function reportEnded(playId, reason = 'ended') {
    if (!current || current.playId !== playId) return;
    socket.emit('videoshare_ended', { playId, reason });
    clearStage();
}

function showTag(video) {
    if (video.tag === 'never') return;
    tagUser.textContent = `@${video.user}`;
    tagTitle.textContent = video.title || '';
    tagTitle.style.display = video.title ? 'block' : 'none';
    tag.classList.add('show');
    if (video.tag === 'start') {
        tagTimer = setTimeout(() => tag.classList.remove('show'), Math.max(1, video.tagSeconds) * 1000);
    }
}

// Corte por tiempo: "elapsed" son los segundos reproducidos desde el inicio pedido
function checkLimit(video, elapsed, setVol) {
    if (!video.limit) return;
    const left = video.limit - elapsed;
    if (video.fade && setVol && left < FADE_SECONDS) {
        setVol(Math.max(0, Math.round(volume * left / FADE_SECONDS)));
    }
    if (left <= 0) reportEnded(video.playId, 'limit');
}

function ttCommand(type, value) {
    if (!ttFrame || !ttFrame.contentWindow) return;
    const msg = { 'x-tiktok-player': true, type };
    if (value !== undefined) msg.value = value;
    ttFrame.contentWindow.postMessage(msg, '*');
}

function play(video) {
    clearStage();
    current = video;
    volume = video.volume ?? volume;
    showTag(video);
    if (['center', 'left', 'right'].includes(video.vertical)) stage.className = `vertical ${video.vertical}`;

    if (video.type === 'youtube') {
        if (!ytApiReady) { pending = video; return; }
        stage.innerHTML = '<div id="yt"></div>';
        ytPlayer = new YT.Player('yt', {
            width: '100%', height: '100%', videoId: video.id,
            playerVars: {
                autoplay: 1, controls: 0, rel: 0, playsinline: 1, origin: location.origin,
                start: video.start || 0,
            },
            events: {
                onReady: (e) => {
                    if (isPreview) e.target.mute(); else e.target.setVolume(volume);
                    e.target.playVideo();
                    let lastTime = 0;
                    watchTimer = setInterval(() => {
                        if (!ytPlayer || typeof ytPlayer.getCurrentTime !== 'function') return;
                        const now = ytPlayer.getCurrentTime();
                        const duration = ytPlayer.getDuration ? ytPlayer.getDuration() : 0;
                        // Los Shorts se repiten solos y el reproductor no avisa ENDED: si llegó
                        // al final (o volvió al principio desde cerca del final), terminó.
                        if (duration > 0 && (now >= duration - 0.3 ||
                                (lastTime >= duration - 1.5 && now < lastTime - 1))) {
                            reportEnded(video.playId);
                            return;
                        }
                        lastTime = now;
                        const elapsed = now - (video.start || 0);
                        checkLimit(video, elapsed, isPreview ? null : (v) => ytPlayer.setVolume(v));
                    }, 250);
                },
                onStateChange: (e) => { if (e.data === YT.PlayerState.ENDED) reportEnded(video.playId); },
                onError: () => reportEnded(video.playId, 'error'),
            },
        });
    } else if (video.type === 'tiktok') {
        const iframe = document.createElement('iframe');
        iframe.src = `https://www.tiktok.com/player/v1/${encodeURIComponent(video.id)}` +
            '?autoplay=1&controls=0&music_info=0&description=0&rel=0&loop=0';
        iframe.allow = 'autoplay; encrypted-media; fullscreen';
        stage.innerHTML = '';
        stage.appendChild(iframe);
        ttFrame = iframe;
        // Por si el player no avisa el final: ningún TikTok debería pasar de 10 minutos
        const fallback = video.limit ? video.limit + 20 : 600;
        fallbackTimer = setTimeout(() => reportEnded(video.playId), fallback * 1000);
    }
}

// Eventos del player de TikTok (postMessage)
window.addEventListener('message', (e) => {
    if (!current || current.type !== 'tiktok') return;
    try { if (!/tiktok\.com$/.test(new URL(e.origin).hostname)) return; } catch (err) { return; }
    let msg = e.data;
    if (typeof msg === 'string') { try { msg = JSON.parse(msg); } catch (err) { return; } }
    if (!msg || !msg['x-tiktok-player']) return;
    if (msg.type === 'onPlayerReady' && isPreview) ttCommand('mute');
    if (msg.type === 'onStateChange' && msg.value === 0) reportEnded(current.playId);
    if (msg.type === 'onCurrentTime' && msg.value) checkLimit(current, Number(msg.value.currentTime) || 0, null);
    if (msg.type === 'onError') reportEnded(current.playId, 'error');
});

socket.on('videoshare_play', play);
socket.on('videoshare_stop', clearStage);
socket.on('videoshare_pause', () => {
    if (ytPlayer && ytPlayer.pauseVideo) ytPlayer.pauseVideo();
    ttCommand('pause');
});
socket.on('videoshare_resume', () => {
    if (ytPlayer && ytPlayer.playVideo) ytPlayer.playVideo();
    ttCommand('play');
});
socket.on('videoshare_volume', (data) => {
    volume = data.volume;
    if (ytPlayer && ytPlayer.setVolume && !isPreview) ytPlayer.setVolume(volume);
});
