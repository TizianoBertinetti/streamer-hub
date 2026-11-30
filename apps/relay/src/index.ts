// Relay oficial de Kick para Streamer Hub. Rutas y contrato: specs/002-contrato-app.md.
// Fase 0: solo /health. El resto se porta en la fase 1.

export default {
    async fetch(request: Request): Promise<Response> {
        const url = new URL(request.url);
        if (request.method === 'GET' && url.pathname === '/health') return Response.json({ ok: true });
        return new Response('no', { status: 404 });
    },
} satisfies ExportedHandler<Env>;
