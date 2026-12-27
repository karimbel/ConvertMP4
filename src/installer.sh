# Lancé par l'application dans son dossier d'outils : yt-dlp, ffmpeg et deno (demandé par YouTube).
set -eu

telecharger() {
    if command -v curl >/dev/null; then
        curl -fsSL --retry 2 -o "$1" "$2"
    else
        wget -qO "$1" "$2"
    fi
}

telecharger yt-dlp.partiel https://github.com/yt-dlp/yt-dlp/releases/latest/download/yt-dlp_linux
chmod +x yt-dlp.partiel
mv yt-dlp.partiel yt-dlp

if ! command -v ffmpeg >/dev/null || ! command -v ffprobe >/dev/null; then
    telecharger ffmpeg.tar.xz https://github.com/yt-dlp/FFmpeg-Builds/releases/download/latest/ffmpeg-master-latest-linux64-gpl.tar.xz
    tar -xJf ffmpeg.tar.xz --strip-components=2 --wildcards '*/bin/ffmpeg' '*/bin/ffprobe'
    rm ffmpeg.tar.xz
fi

telecharger deno.zip https://github.com/denoland/deno/releases/latest/download/deno-x86_64-unknown-linux-gnu.zip
unzip -oq deno.zip || python3 -m zipfile -e deno.zip .
chmod +x deno
rm deno.zip
