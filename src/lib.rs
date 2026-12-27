pub mod args;
pub mod convert;
pub mod display;
pub mod download;
pub mod install;
mod reddit;
mod relay;
pub mod setup;
pub mod tools;
pub mod translate;
pub mod update;

use std::fmt;
use std::path::{Path, PathBuf};

use args::Options;
use tools::Tools;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Stage {
    Removing,
    /// Mise en place de l'application ou de ses outils.
    Installing(&'static str, u32),
    Updating(&'static str, u32),
    Connecting,
    Downloading(u32),
    Converting(u32),
    Transcribing(u32),
    Translating(u32),
    Burning(u32),
}

impl fmt::Display for Stage {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Stage::Removing => f.write_str("désinstallation"),
            Stage::Installing(what, percent) => write!(f, "installation de {what} {percent} %"),
            Stage::Updating(what, percent) => write!(f, "mise à jour de {what} {percent} %"),
            Stage::Connecting => f.write_str("connexion"),
            Stage::Downloading(percent) => write!(f, "téléchargement {percent} %"),
            Stage::Converting(percent) => write!(f, "conversion {percent} %"),
            Stage::Transcribing(percent) => write!(f, "transcription {percent} %"),
            Stage::Translating(percent) => write!(f, "traduction {percent} %"),
            Stage::Burning(percent) => write!(f, "sous-titres {percent} %"),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Failure {
    /// Le site refuse l'accès anonyme ; contient le message d'origine.
    NeedsLogin(String),
    /// Le navigateur est ouvert et verrouille ses cookies.
    BrowserLocked,
    Cancelled,
    /// Des outils ne sont pas encore sur ce PC.
    MissingTools(String),
    Other(String),
}

impl From<String> for Failure {
    fn from(message: String) -> Self {
        Failure::Other(message)
    }
}

impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Failure::NeedsLogin(error) => write!(
                f,
                "{error}\n       Le site demande un compte : connectez-vous dans Firefox, \
                 puis relancez avec --cookies firefox"
            ),
            Failure::BrowserLocked => f.write_str(
                "le navigateur verrouille ses cookies tant qu'il est ouvert : fermez-le \
                 complètement (y compris près de l'horloge), puis relancez",
            ),
            Failure::Cancelled => f.write_str("annulé"),
            Failure::MissingTools(error) | Failure::Other(error) => f.write_str(error),
        }
    }
}

#[derive(Debug, Clone)]
pub struct Converted {
    pub files: Vec<PathBuf>,
    pub warning: Option<String>,
}

/// Du lien aux MP4 : télécharge dans `dir`, puis convertit seulement si nécessaire.
pub fn convert_link(
    url: &str,
    dir: &Path,
    index: usize,
    opts: &Options,
    tools: &Tools,
    status: &dyn Fn(Stage),
) -> Result<Converted, Failure> {
    let run = || {
        create_dir(dir)?;
        let mut result = download::download(url, dir, index, opts, tools, status)?;
        for file in &mut result.files {
            *file = convert::ensure_compatible(file, tools, status)?;
        }
        Ok(result)
    };
    run().map_err(|e| if tools.is_cancelled() { Failure::Cancelled } else { e })
}

pub fn create_dir(dir: &Path) -> Result<(), String> {
    std::fs::create_dir_all(dir)
        .map_err(|e| format!("impossible de créer le dossier {} : {e}", dir.display()))
}

pub fn default_output_dir() -> PathBuf {
    std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .and_then(|home| {
            // « Vidéos » : nom du dossier sur un Linux en français.
            ["Videos", "Vidéos"]
                .map(|name| Path::new(&home).join(name))
                .into_iter()
                .find(|videos| videos.is_dir())
        })
        .map(|videos| videos.join("ConvertMP4"))
        .unwrap_or_else(|| PathBuf::from("videos"))
}
