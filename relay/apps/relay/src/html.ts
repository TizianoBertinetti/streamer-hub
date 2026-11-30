// Página mínima para el navegador, en el estilo de Streamer Hub (papel y tinta, sin scripts).

const ESCAPES: Record<string, string> = { '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' };

export function escaparHtml(texto: string): string {
    return texto.replace(/[&<>"']/g, (c) => ESCAPES[c] ?? c);
}

export function pagina(titulo: string, texto: string, status = 200): Response {
    const t = escaparHtml(titulo);
    const html = `<!doctype html><meta charset="utf-8"><meta name="viewport" content="width=device-width"><title>${t}</title>
<style>body{background:#f3efe6;color:#1f1d1a;font:16px/1.5 system-ui,sans-serif;display:grid;place-items:center;
height:100vh;margin:0}main{max-width:420px;border:1px solid #d6cfc1;background:#faf8f3;padding:28px 32px}
h1{font:600 20px Georgia,serif;margin:0 0 8px}h1::before{content:"";display:inline-block;width:8px;height:8px;
background:#c8412b;margin-right:10px;vertical-align:middle}</style><main><h1>${t}</h1><p>${escaparHtml(texto)}</p></main>`;
    return new Response(html, {
        status,
        headers: {
            'Content-Type': 'text/html; charset=utf-8',
            'Content-Security-Policy': "default-src 'none'; style-src 'unsafe-inline'",
        },
    });
}
