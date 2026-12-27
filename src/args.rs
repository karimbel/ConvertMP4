use std::fmt;
use std::path::{Path, PathBuf};

use crate::translate::Lang;

pub const HELP: &str = "\
convertmp4 - transforme un lien de réseau social en vidéo MP4 (H.264 + AAC)

UTILISATION
  convertmp4 [OPTIONS] <LIEN | FICHIER | LISTE.txt>...
  convertmp4                      sans argument : collez les liens un par un

  LIEN        YouTube, TikTok, Instagram, Facebook, X, Reddit...
  FICHIER     vidéo déjà présente sur le disque (webm, mkv, mov...)
  LISTE.txt   un lien ou un fichier par ligne (# pour commenter)

OPTIONS
  -o, --output <DOSSIER>    dossier de sortie
                            (défaut : Vidéos\\ConvertMP4, ou à côté du fichier source)
  -j, --jobs <N>            vidéos traitées en même temps (défaut : 4)
  -r, --resolution <N>      résolution maximale, ex. 1080 ou 720
  -b, --best                meilleure résolution même si elle impose un réencodage
                            (4K YouTube, par exemple ; plus lent)
  -t, --translate <fr|en>   ajoute une version sous-titrée en français ou en anglais
                            (un fichier local est traduit sans être converti)
      --playlist            télécharge la playlist ou la chaîne entière
                            (sinon : 20 vidéos au plus par lien)
      --cookies <NAVIGATEUR>  utilise votre session (firefox, edge, chrome...)
                            pour les vidéos qui demandent d'être connecté
      --install             installe yt-dlp, ffmpeg et deno, ou met yt-dlp à jour
      --install-all         installe aussi les outils de traduction (8 à 23 Go)
  -h, --help                affiche cette aide
  -V, --version             affiche la version
";

#[derive(Debug, Clone, PartialEq)]
pub enum Input {
    Url(String),
    File(PathBuf),
}

impl fmt::Display for Input {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Input::Url(url) => f.write_str(url),
            Input::File(path) => write!(f, "{}", path.display()),
        }
    }
}

#[derive(Debug, PartialEq)]
pub struct Options {
    pub inputs: Vec<Input>,
    pub output: Option<PathBuf>,
    pub jobs: usize,
    pub resolution: Option<u32>,
    pub best: bool,
    pub playlist: bool,
    pub cookies: Option<String>,
    pub translate: Option<Lang>,
}

#[derive(Debug, PartialEq)]
pub enum Action {
    Help,
    Version,
    Install { translation: bool },
    Run(Options),
}

pub fn parse(argv: &[String]) -> Result<Action, String> {
    let mut opts = Options {
        inputs: Vec::new(),
        output: None,
        jobs: 4,
        resolution: None,
        best: false,
        playlist: false,
        cookies: None,
        translate: None,
    };
    let mut it = argv.iter();
    while let Some(arg) = it.next() {
        let mut value = || {
            it.next()
                .cloned()
                .ok_or_else(|| format!("il manque une valeur après {arg}"))
        };
        match arg.as_str() {
            "-h" | "--help" => return Ok(Action::Help),
            "-V" | "--version" => return Ok(Action::Version),
            "--install" => return Ok(Action::Install { translation: false }),
            "--install-all" => return Ok(Action::Install { translation: true }),
            "-o" | "--output" => opts.output = Some(PathBuf::from(value()?)),
            "-j" | "--jobs" => {
                opts.jobs = positive(arg, &value()?)? as usize;
            }
            "-r" | "--resolution" => opts.resolution = Some(positive(arg, &value()?)?),
            "-b" | "--best" => opts.best = true,
            "-t" | "--translate" => {
                let code = value()?;
                opts.translate =
                    Some(Lang::parse(&code).ok_or_else(|| format!("{arg} attend fr ou en"))?);
            }
            "--playlist" => opts.playlist = true,
            "--cookies" => opts.cookies = Some(value()?),
            other if other.starts_with('-') => return Err(format!("option inconnue : {other}")),
            other => add_input(other, &mut opts.inputs)?,
        }
    }
    Ok(Action::Run(opts))
}

fn positive(name: &str, value: &str) -> Result<u32, String> {
    value
        .trim_end_matches('p')
        .parse()
        .ok()
        .filter(|n| *n > 0)
        .ok_or_else(|| format!("{name} attend un nombre positif, reçu « {value} »"))
}

/// Une ligne du mode interactif : plusieurs liens séparés par des espaces, ou un seul fichier.
pub fn parse_line(line: &str) -> Result<Vec<Input>, String> {
    let line = line.trim();
    let mut inputs = Vec::new();
    if is_url(line) {
        for word in line.split_whitespace() {
            add_input(word, &mut inputs)?;
        }
    } else {
        add_input(line, &mut inputs)?;
    }
    Ok(inputs)
}

fn add_input(raw: &str, inputs: &mut Vec<Input>) -> Result<(), String> {
    let raw = unquote(raw);
    let path = Path::new(raw);
    if !is_url(raw) && has_extension(path, "txt") {
        let bytes = std::fs::read(path).map_err(|e| format!("lecture de {raw} : {e}"))?;
        let text = String::from_utf8_lossy(&bytes);
        for line in text.trim_start_matches('\u{feff}').lines() {
            let line = unquote(line);
            if !line.is_empty() && !line.starts_with('#') {
                push(single(line)?, inputs);
            }
        }
        return Ok(());
    }
    push(single(raw)?, inputs);
    Ok(())
}

fn push(input: Input, inputs: &mut Vec<Input>) {
    if !inputs.contains(&input) {
        inputs.push(input);
    }
}

fn single(raw: &str) -> Result<Input, String> {
    if is_url(raw) {
        return Ok(Input::Url(raw.to_string()));
    }
    let path = Path::new(raw);
    if path.is_file() {
        Ok(Input::File(path.to_path_buf()))
    } else {
        Err(format!(
            "« {raw} » n'est ni un lien http(s) ni un fichier existant"
        ))
    }
}

pub fn is_url(s: &str) -> bool {
    let lower = s.to_ascii_lowercase();
    lower.starts_with("https://") || lower.starts_with("http://")
}

fn unquote(s: &str) -> &str {
    s.trim().trim_matches('"').trim()
}

pub fn has_extension(path: &Path, ext: &str) -> bool {
    path.extension().is_some_and(|e| e.eq_ignore_ascii_case(ext))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(args: &[&str]) -> Result<Options, String> {
        let argv: Vec<String> = args.iter().map(|s| s.to_string()).collect();
        match parse(&argv)? {
            Action::Run(opts) => Ok(opts),
            other => panic!("action inattendue : {other:?}"),
        }
    }

    #[test]
    fn options_and_duplicate_links() {
        let opts = run(&[
            "-j", "2", "-r", "720p", "https://a.b/1", "https://a.b/1", "--best",
        ])
        .unwrap();
        assert_eq!(opts.jobs, 2);
        assert_eq!(opts.resolution, Some(720));
        assert!(opts.best);
        assert_eq!(opts.inputs, [Input::Url("https://a.b/1".into())]);
    }

    #[test]
    fn rejects_bad_arguments() {
        assert!(run(&["-j", "0"]).is_err());
        assert!(run(&["-o"]).is_err());
        assert!(run(&["--inconnu"]).is_err());
        assert!(run(&["pas_un_fichier.webm"]).is_err());
    }

    #[test]
    fn reads_link_list() {
        let list = std::env::temp_dir().join(format!("convertmp4-test-{}.txt", std::process::id()));
        std::fs::write(&list, "\u{feff}https://a.b/1\r\n# non\r\n\r\nhttps://a.b/2\r\n").unwrap();
        let opts = run(&[list.to_str().unwrap()]);
        std::fs::remove_file(&list).unwrap();
        assert_eq!(opts.unwrap().inputs.len(), 2);
    }

    #[test]
    fn interactive_line_accepts_several_links() {
        assert_eq!(parse_line(" https://a.b/1  https://a.b/2 \n").unwrap().len(), 2);
    }
}
