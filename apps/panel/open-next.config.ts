import { defineCloudflareConfig } from '@opennextjs/cloudflare';

// Todas las páginas dependen de la sesión: no hace falta caché incremental
export default defineCloudflareConfig({});
