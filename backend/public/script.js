// MultiChat para OBS (docs/specs/001-chat-nuevo.md). El chat en sí está en /shared/chat.js, que también usa el lienzo.
const params = new URLSearchParams(location.search);

// En OBS, y en la vista previa de la app, el chat se dibuja como en el stream; en un navegador se puede scrollear
const preview = params.get('preview') === '1';
const obs = navigator.userAgent.includes('OBS') || preview;
document.body.classList.toggle('browser-mode', !obs);
if (preview) document.body.dataset.bg = ['light', 'dark'].includes(params.get('bg')) ? params.get('bg') : 'none';

HubChat.mount(document.getElementById('chat-container'), { socket: io(), preview, obs });
