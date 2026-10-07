document.addEventListener('DOMContentLoaded', async () => {
    // Referencias al DOM
    const form = document.getElementById('config-form');
    const inputKick = document.getElementById('kickUsername');
    const inputTiktok = document.getElementById('tiktokUsername');
    const inputTwitch = document.getElementById('twitchUsername');
    const inputYoutube = document.getElementById('youtubeId');
        const saveBtn = document.getElementById('save-btn');
    const copyBtn = document.getElementById('copy-btn');
    const obsLink = document.getElementById('obs-link');

    // Inicializar URL de OBS local
    obsLink.value = window.location.origin + '/';

    // Función para cargar configuración actual del backend
    async function loadConfig() {
        try {
            const response = await fetch('/api/config');
            const config = await response.json();
            
            inputKick.value = config.kickUsername || '';
            inputTiktok.value = config.tiktokUsername || '';
            inputTwitch.value = config.twitchUsername || '';
            inputYoutube.value = config.youtubeId || '';
                    } catch (error) {
            console.error('Error cargando configuración:', error);
        }
    }

    // Función para consultar estados en vivo
    async function pollStatus() {
        try {
            const response = await fetch('/api/status');
            const status = await response.json();

            updateStatusBadge('kick', status.kick);
            updateStatusBadge('tiktok', status.tiktok);
            updateStatusBadge('twitch', status.twitch);
            updateStatusBadge('youtube', status.youtube);

        } catch (error) {
            console.error('Error consultando estado:', error);
        }
    }

    function updateStatusBadge(platform, isConnected) {
        const badge = document.querySelector(`#status-${platform} .status-badge`);
        if (!badge) return;

        if (isConnected) {
            badge.textContent = 'Conectado';
            badge.className = 'status-badge connected';
        } else {
            badge.textContent = 'Desconectado';
            badge.className = 'status-badge disconnected';
        }
    }

    // Guardar nueva configuración
    form.addEventListener('submit', async (e) => {
        e.preventDefault();
        
        const originalText = saveBtn.textContent;
        saveBtn.textContent = 'Guardando y Reconectando...';
        saveBtn.disabled = true;

        const newConfig = {
            kickUsername: inputKick.value.trim(),
            tiktokUsername: inputTiktok.value.trim(),
            twitchUsername: inputTwitch.value.trim(),
            youtubeId: inputYoutube.value.trim()
        };

        try {
            const response = await fetch('/api/config', {
                method: 'POST',
                headers: { 'Content-Type': 'application/json' },
                body: JSON.stringify(newConfig)
            });
            
            if(response.ok) {
                saveBtn.textContent = '¡Éxito!';
                setTimeout(() => {
                    saveBtn.textContent = originalText;
                    saveBtn.disabled = false;
                }, 2000);
            }
        } catch (error) {
            console.error('Error guardando configuración:', error);
            saveBtn.textContent = 'Error al guardar';
            saveBtn.disabled = false;
        }
    });

    // Copiar al portapapeles
    copyBtn.addEventListener('click', () => {
        obsLink.select();
        document.execCommand('copy');
        
        const originalText = copyBtn.textContent;
        copyBtn.textContent = '¡Copiado!';
        setTimeout(() => {
            copyBtn.textContent = originalText;
        }, 2000);
    });

    // Control de ventanas retro (- colapsa contenido, X cierra/oculta ventana)
    document.addEventListener('click', (e) => {
        const btn = e.target.closest('.retro-control-btn');
        if (!btn) return;
        const win = btn.closest('.retro-window');
        if (!win) return;

        if (btn.classList.contains('close') || btn.textContent.trim() === 'X') {
            win.style.display = 'none';
        } else if (btn.textContent.trim() === '-') {
            const content = win.querySelector('.retro-window-content');
            if (content) {
                content.style.display = content.style.display === 'none' ? '' : 'none';
            }
        }
    });

    // Inicialización
    await loadConfig();
    pollStatus();
    setInterval(pollStatus, 2000); // Actualizar estados cada 2 segundos
});


