// Reproductor de VideoShare (fuente de navegador para OBS).
// ?preview=1 -> vista previa silenciada que usa la app de escritorio.
const isPreview = new URLSearchParams(location.search).has('preview');
const socket = io();
const stage = document.getElementById('stage');
const tag = document.getElementById('tag');
const idleHtml = stage.innerHTML;

let ytPlayer = null;
let ytApiReady = false;
let pending = null;
let current = null;
let fallbackTimer = null;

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
    stage.innerHTML = idleHtml;
    tag.style.display = 'none';
    current = null;
    pending = null;
}

function reportEnded(playId) {
    if (!current || current.playId !== playId) return;
    socket.emit('videoshare_ended', { playId });
    clearStage();
}

function play(video) {
    clearStage();
    current = video;
    tag.textContent = `🎬 Pedido por @${video.user}`;
    tag.style.display = 'block';

    if (video.type === 'youtube') {
        if (!ytApiReady) { pending = video; return; }
        stage.innerHTML = '<div id="yt"></div>';
        ytPlayer = new YT.Player('yt', {
            width: '100%', height: '100%', videoId: video.id,
            playerVars: { autoplay: 1, controls: 0, rel: 0, playsinline: 1, origin: location.origin },
            events: {
                onReady: (e) => { if (isPreview) e.target.mute(); e.target.playVideo(); },
                onStateChange: (e) => { if (e.data === YT.PlayerState.ENDED) reportEnded(video.playId); },
                onError: () => reportEnded(video.playId),
            },
        });
    } else if (video.type === 'tiktok') {
        const iframe = document.createElement('iframe');
        iframe.src = `https://www.tiktok.com/player/v1/${encodeURIComponent(video.id)}` +
            '?autoplay=1&controls=0&music_info=0&description=0&rel=0&loop=0';
        iframe.allow = 'autoplay; encrypted-media; fullscreen';
        stage.innerHTML = '';
        stage.appendChild(iframe);
        // Por si el player no avisa el final: ningún TikTok pedido debería pasar de 3 minutos
        fallbackTimer = setTimeout(() => reportEnded(video.playId), 180000);
    }
}

// Eventos del player de TikTok (postMessage)
window.addEventListener('message', (e) => {
    if (!current || current.type !== 'tiktok' || !/tiktok\.com$/.test(new URL(e.origin).hostname)) return;
    let msg = e.data;
    if (typeof msg === 'string') { try { msg = JSON.parse(msg); } catch (err) { return; } }
    if (!msg || !msg['x-tiktok-player']) return;
    if (msg.type === 'onPlayerReady' && isPreview) {
        e.source.postMessage({ 'x-tiktok-player': true, type: 'mute' }, '*');
    }
    if (msg.type === 'onStateChange' && msg.value === 0) reportEnded(current.playId);
});

socket.on('videoshare_play', play);
socket.on('videoshare_stop', clearStage);
