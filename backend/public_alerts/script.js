// Overlay de alertas. La pieza en sí está en /shared/alerts.js, que también usa el lienzo.
HubAlerts.mount(document.getElementById('alerts-container'), { socket: io() });
