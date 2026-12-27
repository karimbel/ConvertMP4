Une cassette VHS qui convertit et/ou traduit vos vidéos. Collez un lien YouTube, TikTok, Instagram, Facebook, X ou Reddit, cliquez, et le MP4 est prêt.

![ConvertMP4](https://raw.githubusercontent.com/karimbel/ConvertMP4/main/docs/convertmp4.png)

### Windows 10 ou 11

Téléchargez **ConvertMP4.exe** ci-dessous, double-cliquez dessus, puis cliquez sur **Installer**.

L'application n'est pas signée. Si Windows affiche un avertissement, cliquez sur **Informations complémentaires**, puis sur **Exécuter quand même**.

### Linux (x86-64)

Téléchargez **ConvertMP4-linux** ci-dessous, rendez-le exécutable (`chmod +x ConvertMP4-linux`), lancez-le, puis cliquez sur **Installer**.

### Pendant l'installation

ConvertMP4 regarde ce qui est déjà sur le PC et coche les outils qui manquent, avec leur taille. Décochez ce que vous ne voulez pas.

| Case | À quoi ça sert | Taille |
| --- | --- | --- |
| yt-dlp, ffmpeg, deno | télécharger et convertir | 0,3 Go sous Windows, 0,2 Go sous Linux |
| Whisper | écouter la vidéo, pour la traduire | 1,6 Go, ou 2,4 Go sous Windows avec une carte NVIDIA |
| Ollama et son modèle | traduire | 6,5 Go, ou 20,5 Go avec une carte NVIDIA d'au moins 12 Go |

| Les outils manquants sont cochés | Ceux déjà installés sont décochés |
| --- | --- |
| ![Écran d'installation, trois outils cochés avec leur taille](https://raw.githubusercontent.com/karimbel/ConvertMP4/main/docs/installation.png) | ![Écran d'installation, deux outils déjà installés et décochés](https://raw.githubusercontent.com/karimbel/ConvertMP4/main/docs/deja-installes.png) |

| L'installation avance | À la désinstallation, on choisit |
| --- | --- |
| ![Installation en cours, à 42 %](https://raw.githubusercontent.com/karimbel/ConvertMP4/main/docs/installation-en-cours.png) | ![Écran de désinstallation, outils à cocher pour les enlever aussi](https://raw.githubusercontent.com/karimbel/ConvertMP4/main/docs/desinstallation.png) |

Pour la désinstaller : **Applications installées** dans les paramètres de Windows. ConvertMP4 demande alors quels outils enlever aussi.

### Mettre à jour

La roue dentée, en haut à droite, met à jour ConvertMP4 et ses outils. Un point rose signale une mise à jour. Si vous avez la version 0.1.4 ou plus ancienne, téléchargez celle-ci une dernière fois à la main.

![Écran des mises à jour, ConvertMP4 et ses outils à cocher](https://raw.githubusercontent.com/karimbel/ConvertMP4/main/docs/mises-a-jour.png)

### Ce qu'elle fait

- Convertit en MP4, en 720p, en 1080p ou dans la qualité maximum.
- Traduit une vidéo en français ou en anglais, avec des sous-titres, sans rien envoyer en ligne. Cette partie est facultative.

Gratuit, code ouvert, écrit en Rust. Ne téléchargez que des vidéos que vous avez le droit de copier.

[Licences des bibliothèques incluses](https://github.com/karimbel/ConvertMP4/blob/main/distribution/LICENCES-TIERS.txt)
