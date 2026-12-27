# ConvertMP4

![La fenêtre de ConvertMP4, en forme de cassette VHS](docs/convertmp4.png)

**Une cassette qui convertit et/ou traduit vos vidéos.**

**Télécharger : [Windows](https://github.com/karimbel/ConvertMP4/releases/latest/download/ConvertMP4.exe) ou [Linux](https://github.com/karimbel/ConvertMP4/releases/latest/download/ConvertMP4-linux)**

Transforme un lien de réseau social (YouTube, TikTok, Instagram, Facebook, X, Reddit...) ou un fichier vidéo en MP4 H.264 + AAC, lisible partout. Et, si vous voulez, la traduit en français ou en anglais, avec des sous-titres, sans rien envoyer en ligne.

*A small app for Windows and Linux, shaped like a VHS tape, that turns a social media link into an MP4 and can add French or English subtitles, translated on your own PC. Written in Rust; the interface is in French.*

## Installation

### Windows 10 ou 11

Téléchargez [ConvertMP4.exe](https://github.com/karimbel/ConvertMP4/releases/latest/download/ConvertMP4.exe) et double-cliquez dessus.

L'application n'est pas signée : si Windows affiche un avertissement, cliquez sur **Informations complémentaires**, puis sur **Exécuter quand même**.

### Linux (x86-64)

Téléchargez [ConvertMP4-linux](https://github.com/karimbel/ConvertMP4/releases/latest/download/ConvertMP4-linux), rendez-le exécutable, puis lancez-le :

```sh
chmod +x ConvertMP4-linux
./ConvertMP4-linux
```

La version Linux est toute nouvelle et n'a pas encore été éprouvée comme celle de Windows : [signalez ce qui ne va pas](https://github.com/karimbel/ConvertMP4/issues). Les polices de Windows n'y étant pas disponibles, l'écriture de l'étiquette est différente des images ci-dessous.

### La première fois

Au premier lien, l'application propose d'installer ce qui lui manque : cliquez sur **Installer**. Elle met en place yt-dlp (téléchargement), ffmpeg (conversion) et deno (requis par YouTube), avec winget sous Windows, dans `~/.local/share/ConvertMP4/outils` sous Linux.

Un site cesse de fonctionner ? Mettre yt-dlp à jour suffit souvent :

- Windows : `winget upgrade yt-dlp.yt-dlp`
- Linux : `~/.local/share/ConvertMP4/outils/yt-dlp -U`

### Portable

ConvertMP4 ne s'installe pas : c'est un seul fichier, qui s'ouvre directement, même depuis une clé USB. Pour l'enlever, supprimez-le.

Seuls ses outils s'installent sur le PC, une fois, avec le bouton **Installer**. Pour s'en passer sous Windows, placez `yt-dlp.exe`, `ffmpeg.exe`, `ffprobe.exe` et `deno.exe` dans le même dossier que `ConvertMP4.exe` : l'application regarde d'abord à côté d'elle.

Elle retient seulement la taille de la fenêtre, dans `%LOCALAPPDATA%\ConvertMP4` sous Windows et `~/.local/share/ConvertMP4` sous Linux. La traduction, elle, n'est pas portable : elle demande Ollama, installé sur le PC.

### Compiler soi-même

Avec [Rust](https://rustup.rs) :

```sh
git clone https://github.com/karimbel/ConvertMP4
cd ConvertMP4
cargo build --release
```

La fenêtre est `target/release/convertmp4-app`, la ligne de commande `target/release/convertmp4`.

### Pour la traduction (facultatif)

Comptez environ 20 Go de disque ; une carte NVIDIA est vivement conseillée.

1. Téléchargez [whisper.cpp](https://github.com/ggml-org/whisper.cpp/releases) : `whisper-cublas-12.4.0-bin-x64.zip` avec une carte NVIDIA, sinon `whisper-bin-x64.zip`. Décompressez-le dans `outils\whisper\programme`.
2. Téléchargez le modèle [ggml-large-v3-turbo.bin](https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-large-v3-turbo.bin) dans `outils\whisper`.
3. Installez [Ollama](https://ollama.com), puis lancez `ollama pull gemma4:26b`, ou `ollama pull qwen2.5:7b` pour un PC plus modeste.

```text
ConvertMP4.exe
outils\whisper\ggml-large-v3-turbo.bin
outils\whisper\programme\Release\whisper-cli.exe
```

Sous Linux, compilez whisper.cpp et placez le programme obtenu ici : `outils/whisper/programme/Release/whisper-cli`. Le reste est identique.

## Utilisation

Ouvrez ConvertMP4, copiez le lien de la vidéo, cliquez sur **Convertir** : le lien se colle tout seul. Le MP4 arrive dans `Vidéos\ConvertMP4`.

| Ça convertit | C'est prêt |
| --- | --- |
| ![La bande passe d'une bobine à l'autre pendant la conversion](docs/conversion.png) | ![Vidéo prête, avec les boutons pour la lire ou la traduire](docs/prete.png) |

Qualité au choix : 720p, 1080p (par défaut) ou maximum (4K). Les deux premières privilégient le H.264 du site, donc sans réencodage ; le maximum est plus lent. Une vidéo n'est jamais agrandie.

La cassette se déplace en la prenant n'importe où. Pour l'agrandir, tirez son bord droit, son bord bas ou le coin entre les deux : les proportions sont gardées, et la taille est retenue pour la fois suivante. Au clavier : `Ctrl` `+` et `Ctrl` `-`.

## Traduction

Quand la vidéo est prête, cliquez sur **Traduire en français** ou **Traduire en anglais**. Pour une vidéo déjà sur le PC, glissez-la dans la fenêtre. La langue parlée est reconnue automatiquement, l'original n'est jamais modifié, et deux fichiers sont créés à côté : `nom FR.mp4` (sous-titres incrustés) et `nom FR.srt` (texte).

| Ça traduit | C'est sous-titré |
| --- | --- |
| ![Traduction en cours, étape 2 sur 3](docs/traduction.png) | ![Vidéo traduite, avec les boutons pour corriger le texte](docs/traduite.png) |

Pour corriger une phrase : **Corriger le texte**, enregistrez, puis **Refaire la vidéo**. Supprimez le `.srt` pour refaire la traduction depuis le début.

Tout se passe sur le PC : Whisper (dossier `outils`, à garder à côté de l'application) écrit ce qui est dit, Ollama traduit avec `gemma4:26b`, ou `qwen2.5:7b` à défaut. Comptez 2 minutes pour une vidéo de 3 minutes.

## Ligne de commande

`convertmp4`, à compiler soi-même, fait la même chose sans fenêtre, avec en plus les listes de liens, les fichiers locaux et les playlists :

```powershell
convertmp4 "https://www.youtube.com/watch?v=..."
convertmp4 liens.txt -o D:\Videos -j 6
convertmp4 clip.webm
convertmp4 --translate fr clip.mp4
```

Mettez les liens entre guillemets : le terminal interprète le caractère `&`. Toutes les options : `convertmp4 --help`.

## Sans compte

Aucun compte ni navigateur n'est nécessaire pour les vidéos publiques. Quand X refuse de répondre, l'outil demande l'adresse de la vidéo à un relais public (fxtwitter, puis vxtwitter), qui reçoit seulement le numéro du post.

Pour Reddit, l'outil passe par le lecteur que Reddit fournit aux autres sites (embed.reddit.com).

Les vidéos privées ne sont pas accessibles. Vimeo réserve ses vidéos aux personnes connectées : en ligne de commande, `--cookies firefox` permet d'utiliser votre session.

## Rapidité

- Le format H.264 + AAC est demandé en priorité : dans la plupart des cas, aucune conversion n'est nécessaire.
- Sinon, la conversion utilise la carte graphique (NVIDIA, Intel ou AMD) si elle est disponible.
- Plusieurs vidéos sont traitées en parallèle.

Ne téléchargez que des vidéos que vous avez le droit de copier.

## Merci à

[yt-dlp](https://github.com/yt-dlp/yt-dlp), [FFmpeg](https://ffmpeg.org), [Deno](https://deno.com), [whisper.cpp](https://github.com/ggml-org/whisper.cpp), [Ollama](https://ollama.com) et [egui](https://github.com/emilk/egui). Chacun garde sa propre licence.

## Licence

[MIT](LICENSE)
