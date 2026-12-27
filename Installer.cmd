@echo off
chcp 65001 >nul
title Installation pour ConvertMP4
echo.
echo  ConvertMP4 a besoin de trois programmes gratuits :
echo    - yt-dlp, pour télécharger les vidéos
echo    - ffmpeg, pour les convertir
echo    - deno, demandé par YouTube
echo.
echo  Windows va les installer, ou les mettre à jour, avec winget.
echo.
where winget >nul 2>nul
if errorlevel 1 goto :sans_winget
winget install --exact --id yt-dlp.yt-dlp --source winget
echo.
rem winget signale aussi une erreur quand tout est déjà à jour : seul le résultat compte.
set "MANQUE="
call :verifier yt-dlp
call :verifier ffmpeg
call :verifier deno
if defined MANQUE goto :echec
echo  C'est prêt. Double-cliquez sur ConvertMP4.exe.
goto :fin

:verifier
where %1.exe >nul 2>nul && exit /b
dir /s /b "%LOCALAPPDATA%\Microsoft\WinGet\%1.exe" >nul 2>nul && exit /b
set "MANQUE=%MANQUE% %1"
exit /b

:sans_winget
echo  winget est introuvable. Installez « Programme d'installation d'application »
echo  depuis le Microsoft Store, puis relancez ce fichier.
goto :fin

:echec
echo  Il manque encore :%MANQUE%
echo  Vérifiez votre connexion, puis relancez ce fichier.

:fin
echo.
pause
