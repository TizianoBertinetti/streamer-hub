@echo off
title Instalador de Streamer Hub
color 0B

echo =======================================================
echo              INSTALADOR DE STREAMER HUB
echo =======================================================
echo.
echo Instala lo que necesita el servidor local (Node.js).
echo Hace falta tener Node.js instalado (nodejs.org).
echo.
pause

echo.
echo Instalando dependencias (puede tardar un minuto)...
cmd /c "npm install"

echo.
echo =======================================================
echo Listo. Para usarlo, abri la app: streamer_hub.pyw
echo (las dependencias de Python van con: py -m pip install -r requirements.txt)
echo =======================================================
pause
