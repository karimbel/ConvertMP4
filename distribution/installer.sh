#!/bin/sh
# Installe ce dont ConvertMP4 a besoin : ffmpeg par le gestionnaire de paquets,
# yt-dlp et deno (demandé par YouTube) à côté de l'application.
set -eu
cd "$(dirname "$0")"

if ! command -v ffmpeg >/dev/null || ! command -v ffprobe >/dev/null || ! command -v curl >/dev/null || ! command -v unzip >/dev/null; then
    echo "Installation de ffmpeg, curl et unzip (votre mot de passe peut être demandé)..."
    if command -v apt-get >/dev/null; then
        sudo apt-get update && sudo apt-get install -y ffmpeg curl unzip
    elif command -v dnf >/dev/null; then
        sudo dnf install -y ffmpeg-free curl unzip
    elif command -v pacman >/dev/null; then
        sudo pacman -S --needed ffmpeg curl unzip
    elif command -v zypper >/dev/null; then
        sudo zypper install -y ffmpeg curl unzip
    else
        echo "Installez ffmpeg, curl et unzip, puis relancez ce fichier." >&2
        exit 1
    fi
fi

echo "Téléchargement de yt-dlp..."
curl -fL --progress-bar -o yt-dlp.partiel https://github.com/yt-dlp/yt-dlp/releases/latest/download/yt-dlp_linux
chmod +x yt-dlp.partiel
mv yt-dlp.partiel yt-dlp

echo "Téléchargement de deno..."
curl -fL --progress-bar -o deno.zip https://github.com/denoland/deno/releases/latest/download/deno-x86_64-unknown-linux-gnu.zip
unzip -oq deno.zip
rm deno.zip

echo "C'est prêt. Lancez ./ConvertMP4"
