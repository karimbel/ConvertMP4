use std::env;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::{Mutex, OnceLock};

pub(crate) const NOT_INSTALLED: &str = "les outils de traduction ne sont pas installés";
pub(crate) const WHISPER_MODEL: &str = "ggml-large-v3-turbo.bin";

/// Emplacements de yt-dlp et ffmpeg, et encodeur H.264 le plus rapide de la machine.
pub struct Tools {
    ytdlp: PathBuf,
    ffmpeg: PathBuf,
    ffprobe: PathBuf,
    path: OsString,
    encoder: OnceLock<&'static str>,
    no_window: bool,
    running: Mutex<Running>,
}

#[derive(Default)]
struct Running {
    pids: Vec<u32>,
    cancelled: bool,
}

impl Tools {
    /// `no_window` : depuis la fenêtre, évite l'apparition de consoles noires.
    pub fn find(needs_download: bool, no_window: bool) -> Result<Self, String> {
        let dirs = search_dirs(true);
        let mut missing = Vec::new();
        let mut get = |name: &str, required: bool| {
            let found = locate(name, &dirs);
            if found.is_none() && required {
                missing.push(name.to_string());
            }
            found.unwrap_or_default()
        };
        let ytdlp = get("yt-dlp", needs_download);
        let ffmpeg = get("ffmpeg", true);
        let ffprobe = get("ffprobe", true);
        if !missing.is_empty() {
            return Err(format!("il manque {} : lancez convertmp4 --install", missing.join(", ")));
        }
        Ok(Tools { ytdlp, ffmpeg, ffprobe, ..Self::bare(&dirs, no_window) })
    }

    /// De quoi lancer Ollama, avant même que le reste soit installé.
    pub(crate) fn local() -> Self {
        Self::bare(&search_dirs(true), true)
    }

    fn bare(dirs: &[PathBuf], no_window: bool) -> Self {
        // yt-dlp cherche lui-même ffmpeg et deno (nécessaire à YouTube) dans le PATH.
        let path = env::join_paths(dirs).unwrap_or_else(|_| env::var_os("PATH").unwrap_or_default());
        Tools {
            ytdlp: PathBuf::new(),
            ffmpeg: PathBuf::new(),
            ffprobe: PathBuf::new(),
            path,
            encoder: OnceLock::new(),
            no_window,
            running: Mutex::default(),
        }
    }

    pub fn ytdlp(&self) -> Command {
        self.command(&self.ytdlp)
    }

    pub(crate) fn whisper(&self) -> Result<(PathBuf, PathBuf), String> {
        find_whisper(true).ok_or_else(|| NOT_INSTALLED.into())
    }

    pub(crate) fn ollama(&self) -> Result<PathBuf, String> {
        find_ollama().ok_or_else(|| NOT_INSTALLED.into())
    }

    /// curl est fourni avec Windows.
    fn curl(&self, url: &str) -> Command {
        let mut cmd = self.command(Path::new("curl"));
        cmd.args(["--silent", "--fail", "--max-time", "15", "--proto", "=https"])
            .args(["--user-agent", "ConvertMP4", "--url", url]);
        cmd
    }

    pub fn http_get(&self, url: &str) -> Option<Vec<u8>> {
        let out = self.curl(url).output().ok()?;
        out.status.success().then_some(out.stdout)
    }

    /// Adresse vers laquelle un lien court redirige.
    pub fn redirect_target(&self, url: &str) -> Option<String> {
        let out = self
            .curl(url)
            .args(["--head", "--output"])
            .arg(if cfg!(windows) { "NUL" } else { "/dev/null" })
            .args(["--write-out", "%{redirect_url}"])
            .output()
            .ok()?;
        let target = String::from_utf8(out.stdout).ok()?;
        (!target.is_empty()).then_some(target)
    }

    /// Le fichier en ligne est-il plus récent que celui du PC ?
    pub(crate) fn changed_since(&self, url: &str, file: &Path) -> bool {
        let out = self
            .curl(url)
            .args(["--head", "--location", "--output"])
            .arg(if cfg!(windows) { "NUL" } else { "/dev/null" })
            .args(["--write-out", "%{http_code}", "--time-cond"])
            .arg(file)
            .output();
        out.is_ok_and(|out| out.stdout == b"200")
    }

    pub fn ffmpeg(&self) -> Command {
        let mut cmd = self.command(&self.ffmpeg);
        cmd.args(["-hide_banner", "-nostdin", "-loglevel", "error"]);
        cmd
    }

    pub fn ffprobe(&self) -> Command {
        self.command(&self.ffprobe)
    }

    pub(crate) fn command(&self, program: &Path) -> Command {
        let mut cmd = Command::new(program);
        cmd.env("PATH", &self.path).stdin(Stdio::null());
        if self.no_window {
            hide_window(&mut cmd);
        }
        cmd
    }

    /// Lance un programme en le gardant annulable jusqu'à l'appel de `wait`.
    pub fn spawn(&self, cmd: &mut Command) -> std::io::Result<Child> {
        let mut running = self.running.lock().unwrap();
        if running.cancelled {
            return Err(std::io::Error::other("annulé"));
        }
        own_group(cmd);
        let child = cmd.spawn()?;
        running.pids.push(child.id());
        Ok(child)
    }

    pub fn wait(&self, child: &mut Child) -> Result<ExitStatus, String> {
        let exit = child.wait().map_err(|e| e.to_string());
        self.running.lock().unwrap().pids.retain(|pid| *pid != child.id());
        exit
    }

    /// Arrête un programme lancé par `spawn` et tout ce qu'il a lancé.
    pub fn stop(&self, child: &mut Child) {
        kill_tree(child.id());
        let _ = self.wait(child);
    }

    /// Arrête ce qui tourne (avec les sous-processus de yt-dlp) et refuse tout nouveau lancement.
    pub fn cancel(&self) {
        let mut running = self.running.lock().unwrap();
        running.cancelled = true;
        for pid in &running.pids {
            kill_tree(*pid);
        }
    }

    pub fn is_cancelled(&self) -> bool {
        self.running.lock().unwrap().cancelled
    }

    /// Carte NVIDIA, Intel ou AMD si elle répond à un essai, sinon le processeur.
    pub fn encoder(&self) -> &'static str {
        self.encoder.get_or_init(|| {
            ["h264_nvenc", "h264_qsv", "h264_amf"]
                .into_iter()
                .find(|name| self.encoder_works(name))
                .unwrap_or("libx264")
        })
    }

    fn encoder_works(&self, name: &str) -> bool {
        self.ffmpeg()
            .args(["-f", "lavfi", "-i", "color=s=320x240:d=0.2", "-c:v", name])
            .args(["-f", "null", "-"])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|s| s.success())
    }
}

/// Hors de Windows, chaque programme a son groupe : `kill_tree` arrête aussi ses enfants.
#[cfg(unix)]
fn own_group(cmd: &mut Command) {
    std::os::unix::process::CommandExt::process_group(cmd, 0);
}

#[cfg(not(unix))]
fn own_group(_: &mut Command) {}

#[cfg(unix)]
fn kill_tree(pid: u32) {
    let _ = Command::new("kill")
        .args(["-KILL", "--", &format!("-{pid}")])
        .stderr(Stdio::null())
        .status();
}

#[cfg(not(unix))]
fn kill_tree(pid: u32) {
    let mut cmd = Command::new("taskkill");
    cmd.args(["/T", "/F", "/PID", &pid.to_string()])
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    hide_window(&mut cmd);
    let _ = cmd.status();
}

#[cfg(windows)]
pub(crate) fn hide_window(cmd: &mut Command) {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    cmd.creation_flags(CREATE_NO_WINDOW);
}

#[cfg(not(windows))]
pub(crate) fn hide_window(_: &mut Command) {}

/// Whisper et son modèle : dossier où l'application installe ses outils, puis « outils » à côté
/// d'elle (ou plus haut, quand elle est lancée depuis target/release).
/// `beside` à faux ignore ceux posés à côté de l'exécutable : ils ne le suivent pas quand on l'installe.
pub(crate) fn find_whisper(beside: bool) -> Option<(PathBuf, PathBuf)> {
    let exe = env::current_exe().unwrap_or_default();
    let beside = exe.ancestors().skip(1).take(if beside { 5 } else { 0 }).map(|dir| dir.join("outils"));
    crate::install::folder()
        .into_iter()
        .chain(beside)
        .map(|dir| dir.join("whisper"))
        .map(|dir| {
            let program = dir.join("programme").join("Release");
            (program.join(format!("whisper-cli{}", env::consts::EXE_SUFFIX)), dir.join(WHISPER_MODEL))
        })
        .find(|(program, model)| program.is_file() && model.is_file())
}

pub(crate) fn find_ollama() -> Option<PathBuf> {
    let mut dirs = search_dirs(false);
    if let Some(local) = env::var_os("LOCALAPPDATA") {
        dirs.push(PathBuf::from(local).join("Programs").join("Ollama"));
    }
    if let Some(dir) = crate::install::folder().map(|dir| dir.join("ollama")) {
        dirs.push(dir.join("bin"));
        dirs.push(dir);
    }
    locate("ollama", &dirs)
}

/// Les outils installés par l'application, tenus à jour, puis (`beside`) le dossier de
/// l'exécutable, puis PATH, puis dossiers winget
/// (absents du PATH tant que le terminal n'a pas été rouvert).
pub(crate) fn search_dirs(beside: bool) -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = crate::install::folder().into_iter().collect();
    if beside && let Some(dir) = env::current_exe().ok().as_deref().and_then(Path::parent) {
        dirs.push(dir.to_path_buf());
    }
    if let Some(path) = env::var_os("PATH") {
        dirs.extend(env::split_paths(&path).filter(|p| p.is_absolute()));
    }
    if let Some(local) = env::var_os("LOCALAPPDATA") {
        let winget = PathBuf::from(local).join("Microsoft").join("WinGet");
        dirs.push(winget.join("Links"));
        for package in subdirs(&winget.join("Packages")) {
            let name = package
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .to_ascii_lowercase();
            if ["yt-dlp", "ffmpeg", "deno"].iter().any(|t| name.contains(t)) {
                for sub in subdirs(&package) {
                    dirs.push(sub.join("bin"));
                }
                dirs.push(package);
            }
        }
    }
    dirs
}

fn subdirs(dir: &Path) -> Vec<PathBuf> {
    std::fs::read_dir(dir)
        .map(|entries| {
            entries
                .flatten()
                .map(|e| e.path())
                .filter(|p| p.is_dir())
                .collect()
        })
        .unwrap_or_default()
}

pub(crate) fn locate(name: &str, dirs: &[PathBuf]) -> Option<PathBuf> {
    let file = format!("{name}{}", env::consts::EXE_SUFFIX);
    dirs.iter().map(|d| d.join(&file)).find(|p| p.is_file())
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    /// yt-dlp lance ffmpeg : annuler doit arrêter les deux.
    #[test]
    fn cancel_stops_children_too() {
        let tools = Tools::find(false, false).unwrap();
        let mut cmd = Command::new("sh");
        cmd.args(["-c", "sleep 30 & echo $!; wait"]).stdout(Stdio::piped());
        let mut child = tools.spawn(&mut cmd).unwrap();
        let mut line = String::new();
        let mut out = std::io::BufReader::new(child.stdout.take().unwrap());
        std::io::BufRead::read_line(&mut out, &mut line).unwrap();
        tools.cancel();
        assert!(!tools.wait(&mut child).unwrap().success());
        // La sortie ne se ferme que lorsque l'enfant est arrêté lui aussi.
        let start = std::time::Instant::now();
        std::io::Read::read_to_string(&mut out, &mut line).unwrap();
        assert!(start.elapsed().as_secs() < 5);
    }
}
