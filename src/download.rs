use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::Stdio;

use crate::args::Options;
use crate::tools::Tools;
use crate::{Converted, Failure, Stage, reddit, relay};

const PROGRESS: &str = "@progression ";
const MAX_WITHOUT_PLAYLIST: usize = 20;

#[derive(Clone, Copy)]
enum Source<'a> {
    Url(&'a str),
    /// Adresse déjà trouvée, avec le nom à donner au fichier.
    Named(&'a str, &'a str),
    /// Fichier décrivant des vidéos déjà trouvées par un relais.
    Info(&'a Path),
}

pub fn download(
    url: &str,
    dir: &Path,
    index: usize,
    opts: &Options,
    tools: &Tools,
    status: &dyn Fn(Stage),
) -> Result<Converted, Failure> {
    let run = |source| run_ytdlp(source, dir, index, opts, tools, status);
    if opts.cookies.is_none()
        && let Some(found) = reddit::find(url, tools)
    {
        let found = found?;
        return run(Source::Named(&found.url, &found.name));
    }
    let direct = run(Source::Url(url));
    if direct.is_ok() || tools.is_cancelled() {
        return direct;
    }
    if opts.cookies.is_none() && url.contains("vimeo.com/") {
        return Err(Failure::Other("Vimeo réserve ses vidéos aux personnes connectées".into()));
    }
    let Some(info) = relay::post_id(url).and_then(|id| relay::video_info(id, tools)) else {
        return direct;
    };
    let file = std::env::temp_dir().join(format!("convertmp4-{}-{index}.json", std::process::id()));
    std::fs::write(&file, info.to_string()).map_err(|e| format!("fichier temporaire : {e}"))?;
    let relayed = run(Source::Info(&file));
    let _ = std::fs::remove_file(&file);
    relayed
}

fn run_ytdlp(
    source: Source,
    dir: &Path,
    index: usize,
    opts: &Options,
    tools: &Tools,
    status: &dyn Fn(Stage),
) -> Result<Converted, Failure> {
    status(Stage::Connecting);

    // Les chemins passent par un fichier UTF-8 : la console Windows abîmerait les accents et emojis.
    let list = std::env::temp_dir().join(format!("convertmp4-{}-{index}.txt", std::process::id()));
    let _ = std::fs::remove_file(&list);

    let mut cmd = tools.ytdlp();
    cmd.args(["--ignore-config", "--newline", "--no-warnings", "--no-mtime"])
        .args(["--concurrent-fragments", "8", "--retries", "5"])
        .args(["--merge-output-format", "mp4", "--remux-video", "mp4"])
        .args(["--format-sort", &format_sort(opts)])
        .arg("--progress-template")
        .arg(format!("download:{PROGRESS}%(progress._percent_str)s"))
        .arg("--paths")
        .arg(dir)
        .args(["--print-to-file", "after_move:filepath"])
        .arg(list.to_string_lossy().replace('%', "%%"));
    if opts.playlist {
        cmd.arg("--yes-playlist");
    } else {
        cmd.args(["--no-playlist", "--playlist-items"])
            .arg(format!("1:{MAX_WITHOUT_PLAYLIST}"));
    }
    if let Some(browser) = &opts.cookies {
        cmd.args(["--cookies-from-browser", browser]);
    }
    let name = match source {
        Source::Named(_, name) => file_name(name),
        _ => "%(title).120B [%(id)s]".into(),
    };
    // Les dimensions distinguent deux qualités d'une même vidéo : sans elles, yt-dlp
    // croirait la seconde déjà téléchargée.
    cmd.arg("--output")
        .arg(name + "%(width& {}x|)s%(height|)s.%(ext)s");
    match source {
        Source::Url(url) | Source::Named(url, _) => cmd.arg("--").arg(url),
        Source::Info(file) => cmd.arg("--load-info-json").arg(file),
    };

    cmd.stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = tools
        .spawn(&mut cmd)
        .map_err(|e| format!("impossible de lancer yt-dlp : {e}"))?;
    let stdout = child.stdout.take().unwrap();
    let mut stderr = child.stderr.take().unwrap();

    // stderr est vidé en parallèle, sinon yt-dlp se bloquerait une fois le tampon plein.
    let errors = std::thread::scope(|scope| {
        let errors = scope.spawn(move || {
            let mut bytes = Vec::new();
            let _ = stderr.read_to_end(&mut bytes);
            String::from_utf8_lossy(&bytes).into_owned()
        });
        for line in BufReader::new(stdout).split(b'\n').map_while(Result::ok) {
            if let Some(percent) = parse_progress(&String::from_utf8_lossy(&line)) {
                status(Stage::Downloading(percent));
            }
        }
        errors.join().unwrap_or_default()
    });
    let exit = tools.wait(&mut child)?;

    let text = std::fs::read_to_string(&list).unwrap_or_default();
    let _ = std::fs::remove_file(&list);
    let files = parse_files(&text);

    if files.is_empty() {
        let error = last_error(&errors).unwrap_or_else(|| "aucune vidéo trouvée à ce lien".into());
        return Err(classify(error));
    }
    let warning = if !exit.success() {
        Some(format!(
            "certains éléments ont échoué : {}",
            last_error(&errors).unwrap_or_else(|| "raison inconnue".into())
        ))
    } else if !opts.playlist && files.len() == MAX_WITHOUT_PLAYLIST {
        Some(format!(
            "limité aux {MAX_WITHOUT_PLAYLIST} premières vidéos du lien (tout prendre : convertmp4 --playlist)"
        ))
    } else {
        None
    };
    Ok(Converted { files, warning })
}

/// Par défaut on préfère H.264 + AAC, déjà lisibles partout : aucun réencodage.
/// Avec --best la résolution passe avant le codec.
fn format_sort(opts: &Options) -> String {
    let res = match opts.resolution {
        Some(max) => format!("res:{max}"),
        None => "res".to_string(),
    };
    if opts.best {
        // SDR d'abord : réencodé en H.264, le HDR aurait des couleurs délavées.
        format!("{res},+hdr,fps,vcodec:h264,acodec:aac")
    } else {
        format!("vcodec:h264,{res},fps,acodec:aac")
    }
}

/// Nom sûr pour Windows et neutre dans un modèle yt-dlp (« % » y est spécial).
/// Le « [numéro] » final est conservé quand le titre est trop long.
fn file_name(name: &str) -> String {
    let (title, id) = name.rsplit_once(" [").unwrap_or((name, ""));
    let mut short = String::new();
    for c in title.chars() {
        if short.len() + c.len_utf8() > 120 {
            break;
        }
        let forbidden = c.is_control() || r#"<>:"/\|?*"#.contains(c);
        short.push(if forbidden { '_' } else { c });
    }
    let name = match id {
        "" => short,
        id => format!("{} [{id}", short.trim_end()),
    };
    name.replace('%', "%%")
}

fn parse_progress(line: &str) -> Option<u32> {
    let value = line.trim().strip_prefix(PROGRESS)?;
    let value: f32 = value.trim().trim_end_matches('%').parse().ok()?;
    Some(value as u32)
}

fn parse_files(text: &str) -> Vec<PathBuf> {
    let mut files: Vec<PathBuf> = Vec::new();
    for line in text.lines().filter(|l| !l.is_empty()) {
        let path = PathBuf::from(line);
        if !files.contains(&path) {
            files.push(path);
        }
    }
    files
}

fn last_error(stderr: &str) -> Option<String> {
    let line = stderr
        .lines()
        .rev()
        .find(|l| l.starts_with("ERROR:"))
        .or_else(|| stderr.lines().rev().find(|l| !l.trim().is_empty()))?;
    Some(line.trim_start_matches("ERROR:").trim().to_string())
}

fn classify(error: String) -> Failure {
    if error.contains("Could not copy") && error.contains("cookie database") {
        Failure::BrowserLocked
    } else if error.to_ascii_lowercase().contains("decrypt") {
        Failure::Other("ce navigateur chiffre ses cookies ; connectez-vous plutôt dans Firefox".into())
    } else if needs_login(&error) {
        Failure::NeedsLogin(error)
    } else {
        Failure::Other(error)
    }
}

fn needs_login(error: &str) -> bool {
    let error = error.to_ascii_lowercase();
    ["403", "401", "log in", "login", "logged-in", "sign in", "cookies", "nsfw"]
        .iter()
        .any(|hint| error.contains(hint))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_cookie_errors() {
        let locked = "Could not copy Chrome cookie database. See https://...";
        assert_eq!(classify(locked.into()), Failure::BrowserLocked);
        let encrypted = classify("Failed to decrypt with DPAPI".into());
        assert!(matches!(encrypted, Failure::Other(m) if m.contains("Firefox")));
        assert!(matches!(classify("HTTP Error 403".into()), Failure::NeedsLogin(_)));
    }

    #[test]
    fn suggests_cookies_only_for_access_errors() {
        assert!(needs_login("Unable to download JSON metadata: HTTP Error 403: Forbidden"));
        assert!(needs_login("Sign in to confirm your age"));
        assert!(!needs_login("[youtube] BaW_jenozKc: This video is unavailable"));
    }

    #[test]
    fn progress_lines() {
        assert_eq!(parse_progress("@progression  42.7%\r"), Some(42));
        assert_eq!(parse_progress("@progression 100.0%"), Some(100));
        assert_eq!(parse_progress("@progression N/A%"), None);
        assert_eq!(parse_progress("[Merger] Merging formats"), None);
    }

    #[test]
    fn file_names_are_safe() {
        assert_eq!(file_name("a/b: 100% ? [x1]"), "a_b_ 100%% _ [x1]");
        assert_eq!(file_name("..\\..\\x [y]"), ".._.._x [y]");
        let long = file_name(&format!("{} [id9]", "é".repeat(200)));
        assert!(long.len() < 130 && long.ends_with("é [id9]"));
    }

    #[test]
    fn keeps_accents_and_removes_duplicates() {
        let files = parse_files("C:\\v\\été 🎬.mp4\r\nC:\\v\\été 🎬.mp4\r\nC:\\v\\b.mp4\r\n");
        assert_eq!(files.len(), 2);
        assert_eq!(files[0], PathBuf::from("C:\\v\\été 🎬.mp4"));
    }

    #[test]
    fn picks_the_error_line() {
        let text = "WARNING: x\nERROR: [TikTok] 1: Video not available\n\n";
        assert_eq!(last_error(text).unwrap(), "[TikTok] 1: Video not available");
        assert_eq!(last_error(""), None);
    }

    /// Réseau requis : `cargo test -- --ignored relay`.
    #[test]
    #[ignore]
    fn relay_downloads_a_public_post() {
        let Ok(crate::args::Action::Run(mut opts)) = crate::args::parse(&[]) else {
            unreachable!()
        };
        opts.resolution = Some(320);
        let tools = Tools::find(true, true).unwrap();
        let info = relay::video_info("2137097127482261882", &tools).expect("relais sans réponse");
        let dir = std::env::temp_dir().join(format!("convertmp4-relay-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let json = dir.join("info.json");
        std::fs::write(&json, info.to_string()).unwrap();
        let result = run_ytdlp(Source::Info(&json), &dir, 99, &opts, &tools, &|_| {});
        let sizes: Vec<u64> = result
            .iter()
            .flat_map(|r| &r.files)
            .map(|f| std::fs::metadata(f).unwrap().len())
            .collect();
        println!("{result:?} {sizes:?}");
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(sizes.len(), 1);
        assert!(sizes[0] > 1_000_000);
    }
}
