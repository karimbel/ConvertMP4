//! Compare ce qui est sur le PC avec les dernières versions publiées, et met à jour ce qui est
//! coché. Rien n'est envoyé : l'application lit seulement les numéros de version sur GitHub.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

use serde_json::Value;

use crate::install::{self, Job, OnProgress, Plan, source};
use crate::setup;
use crate::tools::{Tools, find_ollama, find_whisper, locate, search_dirs};

/// Ce qu'on peut dire d'un outil quand il n'y a rien à mettre à jour.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Status {
    Current,
    Absent,
    /// Installé sans ConvertMP4 : il se met à jour de son côté.
    Apart,
}

/// Les mises à jour trouvées.
#[derive(Debug, Clone)]
pub struct Updates {
    /// Nouvelle version de ConvertMP4.
    pub app: Option<String>,
    /// Mo à télécharger pour chaque ligne de `install::PARTS` ; 0 : rien à faire.
    pub plan: Plan,
    pub status: [Status; 3],
    /// yt-dlp, ffmpeg, deno : ceux à remplacer.
    base: [bool; 3],
    /// La version de whisper.cpp à prendre (« b5907 »).
    whisper: Option<String>,
}

impl Updates {
    /// Interroge GitHub et les outils ; prend deux ou trois secondes.
    pub fn check() -> Result<Self, String> {
        std::thread::scope(|scope| {
            let app = scope.spawn(|| latest("karimbel/ConvertMP4"));
            let ytdlp = scope.spawn(|| outdated("yt-dlp", "yt-dlp/yt-dlp"));
            let ffmpeg = scope.spawn(ffmpeg_outdated);
            let deno = scope.spawn(|| outdated("deno", "denoland/deno"));
            let whisper = scope.spawn(whisper);
            let ollama = scope.spawn(ollama);
            let lost = |_| "la vérification a échoué".to_string();

            let app = app.join().map_err(lost)??;
            let base = [
                ytdlp.join().map_err(lost)??,
                ffmpeg.join().map_err(lost)?,
                deno.join().map_err(lost)??,
            ];
            let (whisper_status, whisper) = whisper.join().map_err(lost)??;
            let (ollama_status, new_ollama) = ollama.join().map_err(lost)??;

            let downloads = install::base_tools();
            let sizes = [
                downloads.iter().zip(base).filter(|(_, old)| *old).map(|((_, d), _)| d.size).sum(),
                if whisper.is_some() { install::whisper_program().size } else { 0 },
                if new_ollama { source::OLLAMA.size } else { 0 },
            ];
            Ok(Updates {
                app: newer(&app, env!("CARGO_PKG_VERSION")).then(|| app.trim_start_matches('v').into()),
                plan: Plan::with(sizes),
                status: [Status::Current, whisper_status, ollama_status],
                base,
                whisper,
            })
        })
    }

    /// ConvertMP4, puis les lignes de `install::PARTS`.
    pub fn available(&self) -> [bool; 4] {
        let [base, whisper, ollama] = self.plan.sizes.map(|size| size > 0);
        [self.app.is_some(), base, whisper, ollama]
    }

    /// Mo à télécharger pour ce qui est coché.
    pub fn total(&self, choice: [bool; 4]) -> u64 {
        let app = if choice[0] && self.app.is_some() { source::APP.size } else { 0 };
        app + self.plan.total([choice[1], choice[2], choice[3]])
    }

    /// Met à jour ce qui est coché, l'application en dernier. Rend son chemin si elle a changé.
    pub fn apply(
        &self,
        choice: [bool; 4],
        cancel: &AtomicBool,
        on_progress: OnProgress,
    ) -> Result<Option<PathBuf>, String> {
        let dir = install::folder().ok_or("le dossier personnel est introuvable")?;
        let temp = dir.join("partiel");
        crate::create_dir(&temp)?;
        let mut job = Job::new(self.total(choice), &dir, &temp, cancel, on_progress);
        if choice[1] {
            job.base(self.base)?;
        }
        if choice[2] && let Some(build) = &self.whisper {
            job.whisper_program(&install::whisper_program().at(build))?;
        }
        if choice[3] && self.plan.sizes[2] > 0 {
            job.ollama_program(&source::OLLAMA.latest())?;
        }
        let mut changed = None;
        if choice[0] && let Some(version) = &self.app {
            let file = job.fetch(&source::APP, false)?;
            changed = Some(setup::replace(&file, version)?);
        }
        let _ = std::fs::remove_dir_all(&temp);
        Ok(changed)
    }
}

/// Le nom de la dernière version publiée, lu dans la redirection de GitHub.
fn latest(repository: &str) -> Result<String, String> {
    let url = format!("https://github.com/{repository}/releases/latest");
    let target = Tools::local().redirect_target(&url);
    let tag = target.as_deref().and_then(|target| target.rsplit_once("/tag/"));
    tag.map(|(_, tag)| tag.to_string())
        .ok_or_else(|| "GitHub ne répond pas : vérifiez la connexion, puis réessayez".into())
}

/// yt-dlp et deno : le PC peut avoir sa propre copie, celle de ConvertMP4 passera devant.
fn outdated(program: &str, repository: &str) -> Result<bool, String> {
    let latest = latest(repository)?;
    let installed = locate(program, &search_dirs(true)).and_then(|path| version(&path, false));
    Ok(installed.is_none_or(|installed| newer(&latest, &installed)))
}

/// ffmpeg est refait chaque jour : on ne propose le nouveau qu'au bout de trois mois.
fn ffmpeg_outdated() -> bool {
    const PATIENCE: Duration = Duration::from_secs(90 * 24 * 3600);
    let dirs = search_dirs(true);
    let (Some(file), Some(_)) = (locate("ffmpeg", &dirs), locate("ffprobe", &dirs)) else {
        return true;
    };
    let age = std::fs::metadata(&file).and_then(|data| data.modified()).ok().and_then(|at| at.elapsed().ok());
    age.is_some_and(|age| age > PATIENCE)
        && Tools::local().changed_since(&source::FFMPEG.url, &file)
}

fn whisper() -> Result<(Status, Option<String>), String> {
    let Some((program, _)) = find_whisper(true) else {
        return Ok((Status::Absent, None));
    };
    if !ours(&program) {
        return Ok((Status::Apart, None));
    }
    let latest = latest("ggml-org/whisper.cpp")?;
    if version(&program, false).is_some_and(|installed| !newer(&latest, &installed)) {
        return Ok((Status::Current, None));
    }
    // Les programmes sont publiés à part ; la page de la version dit sous quel numéro.
    let page = Tools::local().http_get("https://api.github.com/repos/ggml-org/whisper.cpp/releases/latest");
    let page: Value = serde_json::from_slice(&page.unwrap_or_default()).unwrap_or_default();
    Ok((Status::Current, build_in(page["body"].as_str().unwrap_or_default())))
}

fn ollama() -> Result<(Status, bool), String> {
    let Some(program) = find_ollama() else {
        return Ok((Status::Absent, false));
    };
    if !ours(&program) {
        return Ok((Status::Apart, false));
    }
    let latest = latest("ollama/ollama")?;
    // Si un autre Ollama tourne, son numéro est donné en premier : le nôtre est le dernier.
    let installed = version(&program, true);
    Ok((Status::Current, installed.is_none_or(|installed| newer(&latest, &installed))))
}

fn ours(program: &Path) -> bool {
    install::folder().is_some_and(|dir| program.starts_with(dir))
}

/// Le numéro qu'un programme annonce avec « --version ».
fn version(program: &Path, last: bool) -> Option<String> {
    let mut cmd: Command = Tools::local().command(program);
    let out = cmd.arg("--version").output().ok()?;
    let text = [out.stdout, out.stderr].map(|bytes| String::from_utf8_lossy(&bytes).into_owned());
    version_in(&text.join("\n"), last)
}

fn version_in(text: &str, last: bool) -> Option<String> {
    let mut words = text.split_whitespace().filter(|word| {
        let word = word.trim_start_matches('v');
        word.starts_with(|c: char| c.is_ascii_digit()) && word.contains('.')
    });
    let word = if last { words.next_back() } else { words.next() };
    word.map(str::to_string)
}

/// « Nightly build: b5907 », dans les notes de whisper.cpp.
fn build_in(notes: &str) -> Option<String> {
    let after = notes.split_once("Nightly build")?.1;
    let line = after.lines().next()?;
    line.split(|c: char| !c.is_ascii_alphanumeric())
        .find(|word| {
            word.strip_prefix('b').is_some_and(|n| n.len() >= 4 && n.bytes().all(|c| c.is_ascii_digit()))
        })
        .map(str::to_string)
}

/// Compare nombre par nombre : 0.10.0 est plus récent que 0.9.2.
fn newer(latest: &str, installed: &str) -> bool {
    let numbers = |text: &str| -> Vec<u64> {
        let mut numbers: Vec<u64> =
            text.split(|c: char| !c.is_ascii_digit()).filter_map(|n| n.parse().ok()).collect();
        while numbers.last() == Some(&0) {
            numbers.pop();
        }
        numbers
    };
    numbers(latest) > numbers(installed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_are_compared_as_numbers() {
        assert!(newer("v0.1.10", "0.1.9"));
        assert!(newer("2026.12.12", "2026.11.30"));
        assert!(!newer("v0.1.5", "0.1.5"));
        assert!(!newer("v1.9", "1.9.0"));
        // Une version de travail, plus récente que la dernière publiée.
        assert!(!newer("2026.12.12", "2026.12.12.232815"));
    }

    #[test]
    fn versions_are_found_in_the_answers() {
        let deno = "deno 2.9.10 (stable, release, x86_64-pc-windows-msvc)\nv8 15.8.62.23-rusty";
        assert_eq!(version_in(deno, false).unwrap(), "2.9.10");
        assert_eq!(version_in("whisper.cpp version: 1.9.6", false).unwrap(), "1.9.6");
        let ollama = "ollama version is 0.34.4\nWarning: client version is 0.40.26";
        assert_eq!(version_in(ollama, true).unwrap(), "0.40.26");
        assert_eq!(version_in("erreur", false), None);
    }

    #[test]
    fn whisper_build_is_read_in_the_notes() {
        assert_eq!(build_in("Nightly build: [b5907](https://x/b5907)\nb1234").unwrap(), "b5907");
        assert_eq!(build_in("Nightly build: https://github.com/a/tag/b6001").unwrap(), "b6001");
        assert_eq!(build_in("Nightly build:\nb5907"), None);
        assert_eq!(build_in("rien"), None);
    }
}
