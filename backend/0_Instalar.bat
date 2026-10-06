@echo off
title Instalador MultiChat de Uplifto
color 0B

echo =======================================================
echo          INSTALADOR MULTICHAT DE UPLIFTO 🦭
echo =======================================================
echo.
echo Hola! Este instalador va a descargar las dependencias
echo necesarias para que el chat funcione en tu computadora.
echo.
echo Asegurate de tener Node.js instalado antes de continuar.
echo (Si no lo tienes, descargalo en nodejs.org)
echo.
pause

echo.
echo Instalando dependencias (esto puede tardar un minuto)...
cmd /c "npm install"

echo.
echo =======================================================
echo INSTALACION COMPLETADA!
echo Ya puedes cerrar esta ventana y usar 1_Iniciar_Chat.bat
echo =======================================================
pause
