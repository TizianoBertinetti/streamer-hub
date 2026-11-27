// Reproductor de VideoShare (fuente de navegador para OBS).
// ?preview=1 -> vista previa silenciada que usa la app de escritorio.
// La app decide cuánto se reproduce cada video (limit, en segundos; 0 = entero) y desde dónde
// (start); acá se controla el corte porque es la página la que sabe en qué segundo va.
// Hay dos canales: 'video' (se ve en pantalla) y 'music' (canciones pedidas: solo suenan, con un
// rótulo). Mientras hay un video en pantalla, la canción queda en pausa y después sigue.
// YouTube no deja reproducir música con derechos en una página abierta por número de IP (error 150),
// pero sí en «localhost»: si la fuente de OBS quedó con 127.0.0.1, se pasa sola.
if (location.hostname === '127.0.0.1') location.replace(location.href.replace('//127.0.0.1', '//localhost'));

const isPreview = new URLSearchParams(location.search).has('preview');
const socket = io();
const stage = document.getElementById('stage');
const tag = document.getElementById('tag');
const tagUser = document.getElementById('tag-user');
const tagTitle = document.getElementById('tag-title');
const musicBox = document.getElementById('music');
const song = document.getElementById('song');
const songUser = document.getElementById('song-user');
const songTitle = document.getElementById('song-title');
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

// Canal de música
let music = null;           // la canción que suena
let musicPlayer = null;
let musicPending = null;
let musicVolume = 100;
let musicPaused = false;    // en pausa a pedido (no por un video)
let musicWatch = null;
let mixOverlap = true;      // la música sigue sonando con un video en pantalla (si no, se pausa)
let mixDuck = 35;           // volumen de la música (% del suyo) mientras suena un video
let songTimer = null;
let songVisible = false;

if (isPreview) document.body.classList.add('preview');

// --- YouTube IFrame API ---
const ytScript = document.createElement('script');
ytScript.src = 'https://www.youtube.com/iframe_api';
document.head.appendChild(ytScript);
window.onYouTubeIframeAPIReady = () => {
    ytApiReady = true;
    if (pending) { const v = pending; pending = null; play(v); }
    if (musicPending) { const v = musicPending; musicPending = null; playMusic(v); }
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
    syncMusic();
}

function reportEnded(playId, reason = 'ended') {
    if (!current || current.playId !== playId) return;
    socket.emit('videoshare_ended', { playId, reason, channel: 'video' });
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

// Corte por tiempo: "elapsed" son los segundos reproducidos desde el inicio pedido.
// `base` es el volumen del canal; `ended` avisa que se llegó al límite.
function checkLimit(video, elapsed, setVol, base, ended) {
    if (!video.limit) return;
    const left = video.limit - elapsed;
    if (video.fade && setVol && left < FADE_SECONDS) {
        setVol(Math.max(0, Math.round(base * left / FADE_SECONDS)));
    }
    if (left <= 0) ended('limit');
}

// Un reproductor de YouTube en `elementId`. `ended(motivo)` avisa el final; devuelve el reloj que
// lo vigila (hay que cortarlo al destruir el reproductor).
function youtubePlayer(elementId, video, getVolume, ended, onPlayer) {
    let timer = null;
    const player = new YT.Player(elementId, {
        width: '100%', height: '100%', videoId: video.id,
        playerVars: {
            autoplay: 1, controls: 0, rel: 0, playsinline: 1, origin: location.origin,
            start: video.start || 0,
        },
        events: {
            onReady: (e) => {
                if (isPreview) e.target.mute(); else e.target.setVolume(getVolume());
                e.target.playVideo();
                let lastTime = 0;
                timer = setInterval(() => {
                    if (typeof player.getCurrentTime !== 'function') return;
                    const now = player.getCurrentTime();
                    const duration = player.getDuration ? player.getDuration() : 0;
                    // Los Shorts se repiten solos y el reproductor no avisa ENDED: si llegó
                    // al final (o volvió al principio desde cerca del final), terminó.
                    if (duration > 0 && (now >= duration - 0.3 ||
                            (lastTime >= duration - 1.5 && now < lastTime - 1))) {
                        ended('ended');
                        return;
                    }
                    lastTime = now;
                    const elapsed = now - (video.start || 0);
                    checkLimit(video, elapsed, isPreview ? null : (v) => player.setVolume(v), getVolume(), ended);
                }, 250);
                onPlayer(timer);
            },
            onStateChange: (e) => { if (e.data === YT.PlayerState.ENDED) ended('ended'); },
            onError: () => ended('error'),
        },
    });
    return player;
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
    syncMusic();
    showTag(video);
    if (['center', 'left', 'right'].includes(video.vertical)) {
        stage.className = `vertical ${video.vertical}`;
        stage.style.setProperty('--ar', video.aspect || 0.5625);
    }

    if (video.type === 'youtube') {
        if (!ytApiReady) { pending = video; return; }
        stage.innerHTML = '<div id="yt"></div>';
        ytPlayer = youtubePlayer('yt', video, () => volume,
            (reason) => reportEnded(video.playId, reason), (timer) => { watchTimer = timer; });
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
    if (msg.type === 'onCurrentTime' && msg.value) {
        const video = current;
        checkLimit(video, Number(msg.value.currentTime) || 0, null, volume, (r) => reportEnded(video.playId, r));
    }
    if (msg.type === 'onError') reportEnded(current.playId, 'error');
});

// --- Canciones pedidas ---
function clearMusic() {
    if (musicPlayer) { try { musicPlayer.destroy(); } catch (e) {} musicPlayer = null; }
    clearInterval(musicWatch);
    clearTimeout(songTimer);
    musicBox.innerHTML = '';
    song.classList.remove('show');
    music = null;
    musicPending = null;
    musicPaused = false;
    songVisible = false;
}

function musicEnded(playId, reason = 'ended') {
    if (!music || music.playId !== playId) return;
    socket.emit('videoshare_ended', { playId, reason, channel: 'music' });
    clearMusic();
}

// Con un video en pantalla la música baja al `mixDuck` % de su volumen (o se pausa, si no se mezclan)
const musicLevel = () => Math.round(musicVolume * (current && mixOverlap ? mixDuck / 100 : 1));

// La canción suena si no está en pausa y (no hay un video en pantalla o se mezclan); su rótulo, si no hay video
function syncMusic() {
    if (!music) return;
    const hold = musicPaused || (!!current && !mixOverlap);
    song.classList.toggle('show', songVisible && !current);
    if (!musicPlayer || typeof musicPlayer.pauseVideo !== 'function') return;
    if (!isPreview && typeof musicPlayer.setVolume === 'function') musicPlayer.setVolume(musicLevel());
    if (hold) musicPlayer.pauseVideo(); else musicPlayer.playVideo();
}

function playMusic(video) {
    clearMusic();
    if (video.type !== 'youtube') { socket.emit('videoshare_ended', { playId: video.playId, reason: 'error', channel: 'music' }); return; }
    if (!ytApiReady) { musicPending = video; return; }
    music = video;
    musicVolume = video.volume ?? musicVolume;
    if (video.tag !== 'never') {
        songUser.textContent = `@${video.user}`;
        songTitle.textContent = video.title || 'Canción pedida';
        songVisible = true;
        if (video.tag === 'start') {
            songTimer = setTimeout(() => { songVisible = false; song.classList.remove('show'); },
                Math.max(1, video.tagSeconds) * 1000);
        }
    }
    musicBox.innerHTML = '<div id="music-yt"></div>';
    musicPlayer = youtubePlayer('music-yt', video, musicLevel,
        (reason) => musicEnded(video.playId, reason),
        (timer) => { musicWatch = timer; syncMusic(); });
    syncMusic();
}

const isMusic = (data) => !!data && data.channel === 'music';

socket.on('videoshare_play', (video) => {
    // Cada pedido trae cómo mezclar música y video (ajuste de Canciones), de cualquiera de los dos canales
    if (video && typeof video.overlap === 'boolean') mixOverlap = video.overlap;
    if (video && Number.isFinite(video.duck)) mixDuck = video.duck;
    if (isMusic(video)) playMusic(video); else play(video);
});
socket.on('videoshare_stop', (data) => (isMusic(data) ? clearMusic() : clearStage()));
socket.on('videoshare_pause', (data) => {
    if (isMusic(data)) { musicPaused = true; syncMusic(); return; }
    if (ytPlayer && ytPlayer.pauseVideo) ytPlayer.pauseVideo();
    ttCommand('pause');
});
socket.on('videoshare_resume', (data) => {
    if (isMusic(data)) { musicPaused = false; syncMusic(); return; }
    if (ytPlayer && ytPlayer.playVideo) ytPlayer.playVideo();
    ttCommand('play');
});
socket.on('videoshare_volume', (data) => {
    if (isMusic(data)) {
        musicVolume = data.volume;
        if (musicPlayer && musicPlayer.setVolume && !isPreview) musicPlayer.setVolume(musicLevel());
        return;
    }
    volume = data.volume;
    if (ytPlayer && ytPlayer.setVolume && !isPreview) ytPlayer.setVolume(volume);
});
