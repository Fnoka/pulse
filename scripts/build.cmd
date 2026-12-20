@echo off
rem Construit Pulse et son installateur. Le journal complet est ecrit dans build.log.
cd /d "%~dp0.."
powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0build.ps1"
echo.
echo Termine. Vous pouvez fermer cette fenetre.
pause
