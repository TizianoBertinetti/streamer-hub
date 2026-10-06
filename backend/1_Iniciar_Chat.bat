@echo off
title MultiChat de Uplifto
color 0B

echo =======================================================
echo              MULTICHAT DE UPLIFTO 🦭
echo =======================================================
echo.
echo Iniciando el servidor local...
echo.
echo ATENCION: No cierres esta ventana negra mientras estes 
echo transmitiendo o usando el chat en OBS.
echo.
echo Abriendo Panel de Control en tu navegador...
echo.
echo =======================================================

:: Esperar 2 segundos y abrir el navegador (start se ejecuta asincrónicamente)
start "" "http://localhost:3000/dashboard.html"

node server.js

echo.
echo El servidor se ha cerrado o ha ocurrido un error.
pause
