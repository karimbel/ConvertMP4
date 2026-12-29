# ConvertMP4

![La fenêtre de ConvertMP4, en forme de cassette VHS](docs/convertmp4.png)

**Une cassette qui convertit et/ou traduit vos vidéos.**

**Télécharger : [Windows](https://github.com/karimbel/ConvertMP4/releases/latest/download/ConvertMP4.exe) ou [Linux](https://github.com/karimbel/ConvertMP4/releases/latest/download/ConvertMP4-linux)**

Transforme un lien de réseau social (YouTube, TikTok, Instagram, Facebook, X, Reddit...) ou un fichier vidéo en MP4 H.264 + AAC, lisible partout. Et, si vous voulez, la traduit en français ou en anglais, avec des sous-titres, sans rien envoyer en ligne.

*A small app for Windows and Linux, shaped like a VHS tape, that turns a social media link into an MP4 and can add French or English subtitles, translated on your own PC. Written in Rust; the interface is in French.*

## Installation

### Windows 10 ou 11

Téléchargez [ConvertMP4.exe](https://github.com/karimbel/ConvertMP4/releases/latest/download/ConvertMP4.exe), double-cliquez dessus, puis cliquez sur **Installer**. ConvertMP4 s'ouvre tout seul, et vous le retrouvez ensuite dans le menu Démarrer. Aucun compte administrateur n'est demandé.

L'application n'est pas signée : si Windows affiche un avertissement, cliquez sur **Informations complémentaires**, puis sur **Exécuter quand même**.

### Linux (x86-64)

Téléchargez [ConvertMP4-linux](https://github.com/karimbel/ConvertMP4/releases/latest/download/ConvertMP4-linux), rendez-le exécutable, lancez-le, puis cliquez sur **Installer** :

```sh
chmod +x ConvertMP4-linux
./ConvertMP4-linux
```

La version Linux est toute nouvelle et n'a pas encore été éprouvée comme celle de Windows : [signalez ce qui ne va pas](https://github.com/karimbel/ConvertMP4/issues). Les polices de Windows n'y étant pas disponibles, l'écriture de l'étiquette est différente des images ci-dessous.

### Les outils à cocher

ConvertMP4 regarde d'abord quels outils sont déjà sur le PC. Ceux qui manquent sont cochés, avec leur taille ; décochez ce que vous ne voulez pas.

| Case | À quoi ça sert | Taille |
| --- | --- | --- |
| yt-dlp, ffmpeg, deno | télécharger et convertir | 0,3 Go sous Windows, 0,2 Go sous Linux |
| Whisper | écouter la vidéo, pour la traduire | 1,6 Go, ou 2,4 Go sous Windows avec une carte NVIDIA |
| Ollama et son modèle | traduire | 6,5 Go, ou 20,5 Go avec une carte NVIDIA d'au moins 12 Go |

Tout est gratuit et vient des pages officielles de ces projets. Si la place manque sur le disque, l'application le signale avant de commencer. Un téléchargement interrompu peut être relancé. Les outils laissés de côté sont proposés de nouveau quand vous en avez besoin, par exemple en cliquant sur **Traduire en français**.

**Sans installer** ouvre l'application telle quelle, pour l'utiliser depuis une clé USB par exemple.

### Mettre à jour

La roue dentée, en haut à droite, montre les mises à jour de ConvertMP4 et de ses outils. Un point rose signale qu'il y en a. Gardez cochées celles que vous voulez, puis cliquez sur **Mettre à jour** : si ConvertMP4 lui-même a changé, il redémarre tout seul.

![Écran des mises à jour, ConvertMP4 et ses outils à cocher](docs/mises-a-jour.png)

Un site cesse de fonctionner ? Mettre yt-dlp à jour suffit souvent.

- ffmpeg change tous les jours : il n'est proposé que s'il a plus de trois mois.
- « Géré à part » : cet outil était déjà sur le PC, installé sans ConvertMP4, qui s'en sert sans y toucher. Mettez-le à jour depuis son propre site.
- À chaque ouverture, l'application lit les numéros des dernières versions sur GitHub. Elle n'envoie rien sur vous ni sur vos vidéos.

### Désinstaller

- Windows : **Paramètres**, **Applications**, **Applications installées**, ConvertMP4, **Désinstaller**.
- Linux : clic droit sur ConvertMP4 dans le menu des applications, **Désinstaller**.

ConvertMP4 demande quels outils enlever aussi. Il ne propose que ceux qu'il a installés lui-même, et ne touche jamais à vos vidéos.

### Compiler soi-même

Avec [Rust](https://rustup.rs) :

```sh
git clone https://github.com/karimbel/ConvertMP4
cd ConvertMP4
cargo build --release
```

La fenêtre est `target/release/convertmp4-app`, la ligne de commande `target/release/convertmp4`.

## Utilisation

Ouvrez ConvertMP4, copiez le lien de la vidéo, cliquez sur **Convertir** : le lien se colle tout seul. Le MP4 arrive dans `Vidéos\ConvertMP4`.

| Ça convertit | C'est prêt |
| --- | --- |
| ![La bande passe d'une bobine à l'autre pendant la conversion](docs/conversion.png) | ![Vidéo prête, avec les boutons pour la lire ou la traduire](docs/prete.png) |

Qualité au choix : 720p, 1080p (par défaut) ou maximum (4K). Les deux premières privilégient le H.264 du site, donc sans réencodage ; le maximum est plus lent. Une vidéo n'est jamais agrandie.

Quand une vidéo doit être réencodée, pour les sous-titres par exemple, elle pèse au plus deux à trois fois l'original, et reste sous 512 Mo, la limite de X, tant que l'image reste belle : environ 50 minutes en 720p, 25 minutes en 1080p.

La cassette se déplace en la prenant n'importe où. Pour l'agrandir, tirez son bord droit, son bord bas ou le coin entre les deux : les proportions sont gardées, et la taille est retenue pour la fois suivante. Au clavier : `Ctrl` `+` et `Ctrl` `-`.

## Traduction

Quand la vidéo est prête, cliquez sur **Traduire en français** ou **Traduire en anglais**. Pour une vidéo déjà sur le PC, glissez-la dans la fenêtre. La langue parlée est reconnue automatiquement, l'original n'est jamais modifié, et deux fichiers sont créés à côté : `nom FR.mp4` (sous-titres incrustés) et `nom FR.srt` (texte).

| Ça traduit | C'est sous-titré |
| --- | --- |
| ![Traduction en cours, étape 2 sur 3](docs/traduction.png) | ![Vidéo traduite, avec les boutons pour corriger le texte](docs/traduite.png) |

Pour corriger une phrase : **Corriger le texte**, enregistrez, puis **Refaire la vidéo**. Supprimez le `.srt` pour refaire la traduction depuis le début.

Tout se passe sur le PC : Whisper écrit ce qui est dit, Ollama traduit avec `gemma4:26b` si la carte graphique le permet, sinon avec `qwen2.5:7b`, moins précis. Avec une carte NVIDIA, comptez 2 minutes pour une vidéo de 3 minutes ; sans carte graphique, c'est nettement plus long.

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

## Ce que vous pouvez télécharger

Ne téléchargez que des vidéos que vous avez le droit de copier.

Les conditions d'utilisation de nombreux sites, dont YouTube, interdisent le téléchargement sans leur autorisation, même pour un usage personnel. ConvertMP4 ne vous donne pas cette autorisation : vérifiez les conditions du site. Il n'est pas prévu pour les contenus protégés par DRM.

## Merci à

[yt-dlp](https://github.com/yt-dlp/yt-dlp), [FFmpeg](https://ffmpeg.org), [Deno](https://deno.com), [whisper.cpp](https://github.com/ggml-org/whisper.cpp), [Ollama](https://ollama.com) et [egui](https://github.com/emilk/egui). Chacun garde sa propre licence.

## Licence

[MIT](LICENSE)
