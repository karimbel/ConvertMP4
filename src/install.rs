//! Vérifie quels outils sont déjà sur le PC, et installe ceux qui manquent dans le dossier
//! personnel, depuis leurs pages officielles. Ni compte administrateur, ni autre programme :
//! curl et tar sont fournis avec Windows.

use std::borrow::Cow;
use std::env;
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use crate::tools::{Tools, WHISPER_MODEL, find_ollama, find_whisper, hide_window, locate, search_dirs};
use crate::translate;

/// Ce que l'on coche : la conversion, puis les deux moitiés de la traduction.
pub const PARTS: [&str; 3] = ["yt-dlp, ffmpeg, deno", "Whisper (écoute)", "Ollama (traduction)"];

/// Place occupée en plus du téléchargement, une fois les archives ouvertes (Mo).
const UNPACKED: [u64; 3] = [500, 1_000, 4_000];

/// Fichier à télécharger, et sa taille en Mo pour l'annonce et l'avancement.
pub(crate) struct Download {
    name: &'static str,
    pub(crate) url: Cow<'static, str>,
    pub(crate) size: u64,
}

impl Download {
    /// Le même fichier, dans une autre version.
    pub(crate) fn at(&self, tag: &str) -> Self {
        let url = match self.url.split_once("/download/").and_then(|(start, end)| Some((start, end.split_once('/')?.1))) {
            Some((start, file)) => format!("{start}/download/{tag}/{file}").into(),
            None => self.url.clone(),
        };
        Download { url, ..*self }
    }

    /// Le même fichier, dans la dernière version.
    pub(crate) fn latest(&self) -> Self {
        let url = self.at("latest").url.replace("/download/latest/", "/latest/download/").into();
        Download { url, ..*self }
    }
}

const fn download(name: &'static str, size: u64, url: &'static str) -> Download {
    Download { name, url: Cow::Borrowed(url), size }
}

#[cfg(windows)]
pub(crate) mod source {
    use super::{Download, download};
    pub const APP: Download = download(
        "ConvertMP4",
        9,
        "https://github.com/karimbel/ConvertMP4/releases/latest/download/ConvertMP4.exe",
    );
    pub const YTDLP: Download =
        download("yt-dlp", 24, "https://github.com/yt-dlp/yt-dlp/releases/latest/download/yt-dlp.exe");
    pub const FFMPEG: Download = download(
        "ffmpeg",
        208,
        "https://github.com/yt-dlp/FFmpeg-Builds/releases/download/latest/ffmpeg-master-latest-win64-gpl.zip",
    );
    pub const DENO: Download = download(
        "deno",
        44,
        "https://github.com/denoland/deno/releases/latest/download/deno-x86_64-pc-windows-msvc.zip",
    );
    pub const WHISPER: Download = download(
        "Whisper",
        9,
        "https://github.com/ggml-org/whisper.cpp/releases/download/b5907/whisper-bin-x64.zip",
    );
    pub const WHISPER_NVIDIA: Download = download(
        "Whisper",
        736,
        "https://github.com/ggml-org/whisper.cpp/releases/download/b5907/whisper-bin-win-cuda-12.4.0-x64.zip",
    );
    pub const OLLAMA: Download = download(
        "Ollama",
        1_812,
        "https://github.com/ollama/ollama/releases/download/v0.40.26/ollama-windows-amd64.zip",
    );
}

#[cfg(not(windows))]
pub(crate) mod source {
    use super::{Download, download};
    pub const APP: Download = download(
        "ConvertMP4",
        12,
        "https://github.com/karimbel/ConvertMP4/releases/latest/download/ConvertMP4-linux",
    );
    pub const YTDLP: Download = download(
        "yt-dlp",
        41,
        "https://github.com/yt-dlp/yt-dlp/releases/latest/download/yt-dlp_linux",
    );
    pub const FFMPEG: Download = download(
        "ffmpeg",
        66,
        "https://github.com/yt-dlp/FFmpeg-Builds/releases/download/latest/ffmpeg-master-latest-linux64-gpl.tar.xz",
    );
    pub const DENO: Download = download(
        "deno",
        43,
        "https://github.com/denoland/deno/releases/latest/download/deno-x86_64-unknown-linux-gnu.zip",
    );
    pub const WHISPER: Download = download(
        "Whisper",
        10,
        "https://github.com/ggml-org/whisper.cpp/releases/download/b5907/whisper-bin-ubuntu-x64.tar.gz",
    );
    /// Pas de version officielle pour carte NVIDIA sous Linux.
    pub const WHISPER_NVIDIA: Download = WHISPER;
    pub const OLLAMA: Download = download(
        "Ollama",
        1_757,
        "https://github.com/ollama/ollama/releases/download/v0.40.26/ollama-linux-amd64.tar.zst",
    );
}

const WHISPER_DATA: Download = download(
    "Whisper",
    1_625,
    "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-large-v3-turbo.bin",
);
/// gemma4:26b et qwen2.5:7b.
const MODEL_SIZES: [u64; 2] = [18_731, 4_683];

/// Là où l'application range ses outils.
pub fn folder() -> Option<PathBuf> {
    Some(base()?.join("ConvertMP4").join("outils"))
}

fn base() -> Option<PathBuf> {
    if cfg!(windows) {
        env::var_os("LOCALAPPDATA").map(PathBuf::from)
    } else {
        Some(PathBuf::from(env::var_os("HOME")?).join(".local").join("share"))
    }
}

/// État des outils sur ce PC.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Plan {
    /// Mo à télécharger pour chaque ligne de `PARTS` ; 0 : déjà installé.
    pub sizes: [u64; 3],
    /// Mo libres sur le disque.
    pub free: Option<u64>,
}

impl Plan {
    pub fn check() -> Self {
        let dirs = search_dirs(true);
        let absent = |programs: &[&str]| programs.iter().any(|p| locate(p, &dirs).is_none());
        let mut sizes = [0; 3];
        for (programs, download) in base_tools() {
            if absent(programs) {
                sizes[0] += download.size;
            }
        }
        if find_whisper(true).is_none() {
            sizes[1] = whisper_program().size + WHISPER_DATA.size;
        }
        if find_ollama().is_none() {
            sizes[2] += source::OLLAMA.size;
        }
        if !translate::model_installed() {
            sizes[2] += MODEL_SIZES[if big_model() { 0 } else { 1 }];
        }
        Plan::with(sizes)
    }

    pub(crate) fn with(sizes: [u64; 3]) -> Self {
        let free = if sizes == [0; 3] { None } else { base().and_then(|dir| free_space(&dir)) };
        Plan { sizes, free }
    }

    pub fn total(&self, parts: [bool; 3]) -> u64 {
        (0..3).filter(|&i| parts[i]).map(|i| self.sizes[i]).sum()
    }

    /// Mo qu'il manque sur le disque pour installer ces lignes.
    pub fn lacking(&self, parts: [bool; 3]) -> u64 {
        let extra: u64 =
            (0..3).filter(|&i| parts[i] && self.sizes[i] > 0).map(|i| UNPACKED[i]).sum();
        self.free.map_or(0, |free| (self.total(parts) + extra).saturating_sub(free))
    }
}

pub(crate) fn base_tools() -> [(&'static [&'static str], Download); 3] {
    [
        (&["yt-dlp"], source::YTDLP),
        (&["ffmpeg", "ffprobe"], source::FFMPEG),
        (&["deno"], source::DENO),
    ]
}

pub(crate) fn whisper_program() -> Download {
    if graphics_memory() >= 4_000 { source::WHISPER_NVIDIA } else { source::WHISPER }
}

/// Le meilleur modèle demande une carte graphique d'au moins 12 Go.
fn big_model() -> bool {
    graphics_memory() >= 11_000
}

/// Mémoire de la carte NVIDIA en Mo ; 0 s'il n'y en a pas.
fn graphics_memory() -> u64 {
    static MEMORY: std::sync::OnceLock<u64> = std::sync::OnceLock::new();
    *MEMORY.get_or_init(|| {
        let mut cmd = quiet(system("nvidia-smi"));
        cmd.args(["--query-gpu=memory.total", "--format=csv,noheader,nounits"]);
        let out = cmd.stdout(Stdio::piped()).output();
        let text = out.map(|out| String::from_utf8_lossy(&out.stdout).into_owned());
        text.unwrap_or_default().lines().filter_map(|line| line.trim().parse().ok()).max().unwrap_or(0)
    })
}

#[cfg(windows)]
fn free_space(dir: &Path) -> Option<u64> {
    use std::os::windows::ffi::OsStrExt;
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetDiskFreeSpaceExW(dir: *const u16, free: *mut u64, total: *mut u64, all: *mut u64) -> i32;
    }
    let wide: Vec<u16> = dir.as_os_str().encode_wide().chain([0]).collect();
    let mut free = 0;
    let null = std::ptr::null_mut();
    // Sûr : le chemin finit par un zéro, et les deux dernières valeurs sont facultatives.
    let ok = unsafe { GetDiskFreeSpaceExW(wide.as_ptr(), &mut free, null, null) };
    (ok != 0).then_some(free / 1_000_000)
}

#[cfg(not(windows))]
fn free_space(_: &Path) -> Option<u64> {
    let out = Command::new("df").args(["-Pk"]).arg(env::var_os("HOME")?).output().ok()?;
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    let blocks: u64 = text.lines().nth(1)?.split_whitespace().nth(3)?.parse().ok()?;
    Some(blocks * 1_024 / 1_000_000)
}

/// Avancement : nom de l'outil en cours, et part de l'ensemble.
pub type OnProgress<'a> = &'a dyn Fn(&'static str, u32);

/// Installe les lignes cochées qui manquent. Interrompu par `cancel`, garde ce qui est déjà prêt.
/// `update` : remplace aussi le yt-dlp de l'application par le dernier.
pub fn install(
    parts: [bool; 3],
    update: bool,
    cancel: &AtomicBool,
    on_progress: OnProgress,
) -> Result<(), String> {
    let dir = folder().ok_or("le dossier personnel est introuvable")?;
    let temp = dir.join("partiel");
    crate::create_dir(&temp)?;
    let own_ytdlp = locate("yt-dlp", std::slice::from_ref(&dir)).is_some();
    let extra = if update && own_ytdlp { source::YTDLP.size } else { 0 };
    let total = Plan::check().total(parts) + extra;
    let mut job = Job::new(total, &dir, &temp, cancel, on_progress);
    if parts[0] {
        job.base([update && own_ytdlp, false, false])?;
    }
    if parts[1] && find_whisper(true).is_none() {
        job.whisper()?;
    }
    if parts[2] {
        job.ollama()?;
    }
    let _ = std::fs::remove_dir_all(&temp);
    Ok(())
}

pub(crate) struct Job<'a> {
    total: u64,
    /// Mo déjà passés.
    before: u64,
    dir: &'a Path,
    /// Les fichiers sont préparés ici, puis mis en place : jamais d'outil à moitié écrit.
    temp: &'a Path,
    cancel: &'a AtomicBool,
    on_progress: OnProgress<'a>,
}

impl<'a> Job<'a> {
    pub(crate) fn new(
        total: u64,
        dir: &'a Path,
        temp: &'a Path,
        cancel: &'a AtomicBool,
        on_progress: OnProgress<'a>,
    ) -> Self {
        Job { total: total.max(1), before: 0, dir, temp, cancel, on_progress }
    }

    /// Installe ce qui manque ; `renew` : ceux à remplacer même s'ils sont là.
    pub(crate) fn base(&mut self, renew: [bool; 3]) -> Result<(), String> {
        for ((programs, download), renew) in base_tools().into_iter().zip(renew) {
            let dirs = search_dirs(true);
            let missing = programs.iter().any(|p| locate(p, &dirs).is_none());
            if !missing && !renew {
                continue;
            }
            let file = self.fetch(&download, false)?;
            if programs[0] == "yt-dlp" {
                make_executable(&file)?;
                put(&file, &self.dir.join(exe("yt-dlp")))?;
                continue;
            }
            let folder = self.open(&file, download.name)?;
            for program in programs {
                let found = find(&folder, &exe(program))
                    .ok_or_else(|| format!("{program} est introuvable dans l'archive"))?;
                make_executable(&found)?;
                put(&found, &self.dir.join(exe(program)))?;
            }
        }
        Ok(())
    }

    fn whisper(&mut self) -> Result<(), String> {
        let home = self.dir.join("whisper");
        let download = whisper_program();
        if home.join("programme").join("Release").join(exe("whisper-cli")).is_file() {
            self.before += download.size;
        } else {
            self.whisper_program(&download)?;
        }
        let model = self.fetch(&WHISPER_DATA, true)?;
        put(&model, &home.join(WHISPER_MODEL))
    }

    /// Le programme sans son modèle, qui ne change pas.
    pub(crate) fn whisper_program(&mut self, download: &Download) -> Result<(), String> {
        let home = self.dir.join("whisper").join("programme");
        crate::create_dir(&home)?;
        let file = self.fetch(download, true)?;
        let folder = self.open(&file, download.name)?;
        let found = find(&folder, &exe("whisper-cli"))
            .ok_or("whisper-cli est introuvable dans l'archive")?;
        make_executable(&found)?;
        put(found.parent().unwrap_or(&folder), &home.join("Release"))
    }

    pub(crate) fn ollama_program(&mut self, download: &Download) -> Result<(), String> {
        // « latest » change de contenu : un début de téléchargement ne serait plus le bon.
        let file = self.fetch(download, !download.url.contains("/latest/"))?;
        let folder = self.open(&file, download.name)?;
        put(&folder, &self.dir.join("ollama"))
    }

    fn ollama(&mut self) -> Result<(), String> {
        if find_ollama().is_none() {
            self.ollama_program(&source::OLLAMA)?;
        }
        if translate::model_installed() {
            return Ok(());
        }
        let big = big_model();
        let size = MODEL_SIZES[if big { 0 } else { 1 }];
        let tools = Tools::local();
        if translate::own_models().is_none() {
            // Le modèle rejoint ceux d'un Ollama déjà présent : à retenir pour la désinstallation.
            let _ = std::fs::write(self.dir.join(ADDED_MODEL), translate::MODELS[if big { 0 } else { 1 }]);
        }
        translate::pull(big, &tools, &|bytes| {
            self.report("le modèle", bytes, size);
            !self.cancelled()
        })
        .map_err(|e| if self.cancelled() { CANCELLED.into() } else { e })
    }

    fn cancelled(&self) -> bool {
        self.cancel.load(Ordering::Relaxed)
    }

    fn report(&self, name: &'static str, bytes: u64, size: u64) {
        let done = self.before + (bytes / 1_000_000).min(size);
        (self.on_progress)(name, (done * 100 / self.total).min(99) as u32);
    }

    /// `resume` : reprend un téléchargement interrompu (adresses dont le contenu ne change pas).
    pub(crate) fn fetch(&mut self, download: &Download, resume: bool) -> Result<PathBuf, String> {
        let name = download.url.rsplit('/').next().unwrap_or_default();
        let file = self.temp.join(name);
        if !resume {
            let _ = std::fs::remove_file(&file);
        }
        let mut code = self.curl(download, &file)?;
        if matches!(code, Some(22 | 33)) && file.exists() {
            // Reprise refusée par le site : repart de zéro.
            let _ = std::fs::remove_file(&file);
            code = self.curl(download, &file)?;
        }
        // Après une coupure, le début reste là pour le prochain essai.
        if code != Some(0) {
            return Err(format!(
                "{} n'a pas pu être téléchargé : vérifiez la connexion et la place sur le disque",
                download.name
            ));
        }
        self.before += download.size;
        Ok(file)
    }

    /// Rend le code de sortie de curl.
    fn curl(&self, download: &Download, file: &Path) -> Result<Option<i32>, String> {
        let mut curl = quiet(system("curl"));
        curl.args(["--silent", "--fail", "--location", "--proto", "=https", "--retry", "3"])
            .args(["--connect-timeout", "20", "--speed-limit", "1000", "--speed-time", "60"])
            .args(["--continue-at", "-", "--output"])
            .args([file.as_os_str(), OsStr::new(&*download.url)]);
        let mut wget = quiet("wget".into());
        wget.args([OsStr::new("-qcO"), file.as_os_str(), OsStr::new(&*download.url)]);
        // Certains Linux n'ont que wget.
        let mut child = curl
            .spawn()
            .or_else(|_| wget.spawn())
            .map_err(|_| "curl est introuvable : installez-le, puis réessayez")?;
        loop {
            if let Some(status) = child.try_wait().map_err(|e| e.to_string())? {
                return Ok(status.code());
            }
            if self.cancelled() {
                let _ = child.kill();
                let _ = child.wait();
                return Err(CANCELLED.into());
            }
            let bytes = std::fs::metadata(file).map_or(0, |data| data.len());
            self.report(download.name, bytes, download.size);
            std::thread::sleep(Duration::from_millis(200));
        }
    }

    /// Ouvre une archive dans son propre dossier, puis la supprime.
    fn open(&self, archive: &Path, name: &str) -> Result<PathBuf, String> {
        let folder = self.temp.join(name);
        let _ = std::fs::remove_dir_all(&folder);
        crate::create_dir(&folder)?;
        let mut tar = quiet(system("tar"));
        tar.arg("-xf").arg(archive).arg("-C").arg(&folder);
        let mut commands = vec![tar];
        if !cfg!(windows) && archive.extension() == Some(OsStr::new("zip")) {
            // Le tar de Linux ne lit pas les .zip.
            let mut unzip = quiet("unzip".into());
            unzip.arg("-oq").arg(archive).arg("-d").arg(&folder);
            let mut python = quiet("python3".into());
            python.args(["-m", "zipfile", "-e"]).arg(archive).arg(&folder);
            commands = vec![unzip, python];
        }
        if !commands.iter_mut().any(|cmd| cmd.status().is_ok_and(|status| status.success())) {
            let help = if cfg!(windows) { "" } else { " (il faut xz, zstd et unzip)" };
            return Err(format!("{name} n'a pas pu être décompressé{help} : réessayez"));
        }
        let _ = std::fs::remove_file(archive);
        Ok(folder)
    }
}

/// L'erreur rendue quand `cancel` a interrompu l'installation.
pub const CANCELLED: &str = "annulé";

/// Met en place un fichier ou un dossier. L'antivirus peut le retenir un instant : insiste.
fn put(from: &Path, to: &Path) -> Result<(), String> {
    let mut result = Ok(());
    for _ in 0..20 {
        if to.is_dir() {
            let _ = std::fs::remove_dir_all(to);
        }
        result = std::fs::rename(from, to);
        if result.is_ok() {
            break;
        }
        std::thread::sleep(Duration::from_millis(500));
    }
    result.map_err(|e| format!("écriture de {} : {e}", to.display()))
}

fn find(dir: &Path, name: &str) -> Option<PathBuf> {
    let entries: Vec<PathBuf> =
        std::fs::read_dir(dir).ok()?.flatten().map(|entry| entry.path()).collect();
    let here = entries.iter().find(|path| path.is_file() && path.ends_with(name)).cloned();
    here.or_else(|| entries.iter().filter(|path| path.is_dir()).find_map(|path| find(path, name)))
}

fn exe(program: &str) -> String {
    format!("{program}{}", env::consts::EXE_SUFFIX)
}

/// Sous Windows, le programme du système, et non un homonyme trouvé dans le PATH.
pub(crate) fn system(name: &str) -> PathBuf {
    match env::var_os("SYSTEMROOT") {
        Some(root) if cfg!(windows) => PathBuf::from(root).join("System32").join(exe(name)),
        _ => name.into(),
    }
}

pub(crate) fn quiet(program: PathBuf) -> Command {
    let mut cmd = Command::new(program);
    cmd.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    hide_window(&mut cmd);
    cmd
}

#[cfg(unix)]
pub(crate) fn make_executable(file: &Path) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(file, std::fs::Permissions::from_mode(0o755))
        .map_err(|e| format!("{} : {e}", file.display()))
}

#[cfg(not(unix))]
pub(crate) fn make_executable(_: &Path) -> Result<(), String> {
    Ok(())
}

/// Reprend les outils posés à côté de l'exécutable, qui ne le suivraient pas une fois installé.
pub(crate) fn adopt() -> Result<(), String> {
    let dir = folder().ok_or("le dossier personnel est introuvable")?;
    crate::create_dir(&dir)?;
    let (kept, all) = (search_dirs(false), search_dirs(true));
    let same = |from: &Path, to: &Path| {
        share(from, to).map_err(|e| format!("copie vers {} : {e}", to.display()))
    };
    for (programs, _) in base_tools() {
        for program in programs.iter().filter(|p| locate(p, &kept).is_none()) {
            if let Some(found) = locate(program, &all) {
                same(&found, &dir.join(exe(program)))?;
            }
        }
    }
    if find_whisper(false).is_none()
        && let Some((program, model)) = find_whisper(true)
    {
        let home = dir.join("whisper");
        let target = home.join("programme").join("Release");
        same(program.parent().unwrap_or(&program), &target)?;
        same(&model, &home.join(WHISPER_MODEL))?;
    }
    Ok(())
}

/// Un second nom pour le même fichier, sinon une copie si le disque est différent.
fn share(from: &Path, to: &Path) -> std::io::Result<()> {
    if from.is_dir() {
        std::fs::create_dir_all(to)?;
        for entry in std::fs::read_dir(from)? {
            let entry = entry?;
            share(&entry.path(), &to.join(entry.file_name()))?;
        }
        return Ok(());
    }
    if to.exists() {
        std::fs::remove_file(to)?;
    }
    std::fs::hard_link(from, to).or_else(|_| std::fs::copy(from, to).map(|_| ()))
}

/// Retient quel modèle a été ajouté à l'Ollama de l'utilisateur.
const ADDED_MODEL: &str = "modele-ajoute.txt";

/// Ce que l'application a installé elle-même, ligne par ligne.
fn own_files() -> [Vec<PathBuf>; 3] {
    let Some(dir) = folder() else {
        return Default::default();
    };
    let list = |names: &[String]| {
        names.iter().map(|name| dir.join(name)).filter(|path| path.exists()).collect()
    };
    [
        list(&["yt-dlp", "ffmpeg", "ffprobe", "deno"].map(exe)),
        list(&["whisper".into()]),
        list(&["ollama".into(), "modeles".into(), ADDED_MODEL.into()]),
    ]
}

/// Place à récupérer en Mo si on enlève chaque ligne de `PARTS` ; 0 : rien à nous.
pub fn installed_sizes() -> [u64; 3] {
    let own = own_files();
    let mut sizes = [0; 3];
    for (size, files) in sizes.iter_mut().zip(&own) {
        let bytes: u64 = files.iter().map(|path| weight(path)).sum();
        *size = if files.is_empty() { 0 } else { (bytes / 1_000_000).max(1) };
    }
    if own[2].iter().any(|path| path.ends_with(ADDED_MODEL)) {
        sizes[2] += MODEL_SIZES[if added_model().as_deref() == Some(translate::MODELS[0]) { 0 } else { 1 }];
    }
    sizes
}

fn added_model() -> Option<String> {
    std::fs::read_to_string(folder()?.join(ADDED_MODEL)).ok()
}

fn weight(path: &Path) -> u64 {
    match std::fs::symlink_metadata(path) {
        Ok(data) if data.is_dir() => {
            let entries = std::fs::read_dir(path).into_iter().flatten().flatten();
            entries.map(|entry| weight(&entry.path())).sum()
        }
        Ok(data) => data.len(),
        Err(_) => 0,
    }
}

/// Supprime les outils cochés, seulement ceux que l'application a installés.
pub(crate) fn remove(parts: [bool; 3]) -> Result<(), String> {
    if parts[2] && let Some(model) = added_model() {
        translate::remove_model(&model, &Tools::local())?;
    }
    for (files, _) in own_files().iter().zip(parts).filter(|(_, wanted)| *wanted) {
        for path in files {
            let result =
                if path.is_dir() { std::fs::remove_dir_all(path) } else { std::fs::remove_file(path) };
            result.map_err(|e| format!("suppression de {} : {e}", path.display()))?;
        }
    }
    if let Some(dir) = folder() {
        let _ = std::fs::remove_dir_all(dir.join("partiel"));
        let _ = std::fs::remove_dir(dir);
    }
    Ok(())
}

/// Efface les réglages de l'application.
pub(crate) fn forget() {
    if let Some(dir) = base().map(|base| base.join("ConvertMP4")) {
        for name in ["taille.txt", "installation.txt"] {
            let _ = std::fs::remove_file(dir.join(name));
        }
        let _ = std::fs::remove_dir(dir);
    }
}

/// L'installation a-t-elle déjà été proposée ? Refuser la traduction une fois suffit.
pub fn already_offered() -> bool {
    memo().is_some_and(|file| file.exists())
}

pub fn remember_offer() {
    if let Some(file) = memo() {
        let _ = std::fs::create_dir_all(file.parent().unwrap_or(&file));
        let _ = std::fs::write(file, "Installation déjà proposée.");
    }
}

fn memo() -> Option<PathBuf> {
    Some(base()?.join("ConvertMP4").join("installation.txt"))
}

#[cfg(test)]
mod tests {
    use super::{Plan, source};

    #[test]
    fn other_versions_keep_the_file_name() {
        let ollama = source::OLLAMA.latest().url;
        assert!(ollama.starts_with("https://github.com/ollama/ollama/releases/latest/download/ollama-"));
        let whisper = source::WHISPER.at("b6001").url;
        assert!(whisper.contains("/releases/download/b6001/whisper-bin-"));
    }

    #[test]
    fn disk_space_counts_only_checked_parts() {
        let plan = Plan { sizes: [276, 2_361, 0], free: Some(1_000) };
        assert_eq!(plan.total([true, true, true]), 2_637);
        assert_eq!(plan.lacking([true, false, true]), 0);
        assert_eq!(plan.lacking([true, true, true]), 3_137);
        assert_eq!(Plan { free: None, ..plan }.lacking([true; 3]), 0);
    }
}
