use std::env;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::{Mutex, OnceLock};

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
        let dirs = search_dirs();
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
        // yt-dlp cherche lui-même ffmpeg et deno (nécessaire à YouTube) dans le PATH.
        let path = env::join_paths(&dirs).unwrap_or_else(|_| env::var_os("PATH").unwrap_or_default());
        Ok(Tools {
            ytdlp,
            ffmpeg,
            ffprobe,
            path,
            encoder: OnceLock::new(),
            no_window,
            running: Mutex::default(),
        })
    }

    pub fn ytdlp(&self) -> Command {
        self.command(&self.ytdlp)
    }

    /// Whisper et son modèle, dans « outils/whisper » à côté de l'application
    /// (ou plus haut, quand elle est lancée depuis target/release).
    pub(crate) fn whisper(&self) -> Result<(PathBuf, PathBuf), String> {
        let exe = env::current_exe().unwrap_or_default();
        exe.ancestors()
            .skip(1)
            .take(5)
            .map(|dir| dir.join("outils").join("whisper"))
            .map(|dir| {
                let program = dir.join("programme").join("Release");
                let name = format!("whisper-cli{}", env::consts::EXE_SUFFIX);
                (program.join(name), dir.join("ggml-large-v3-turbo.bin"))
            })
            .find(|(program, model)| program.is_file() && model.is_file())
            .ok_or_else(|| {
                "Whisper est introuvable : installez-le dans le dossier « outils » (voir le README)"
                    .into()
            })
    }

    pub(crate) fn ollama(&self) -> Result<PathBuf, String> {
        let mut dirs: Vec<PathBuf> = env::split_paths(&self.path).collect();
        if let Some(local) = env::var_os("LOCALAPPDATA") {
            dirs.push(PathBuf::from(local).join("Programs").join("Ollama"));
        }
        locate("ollama", &dirs).ok_or_else(|| "Ollama n'est pas installé (ollama.com)".into())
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
fn hide_window(cmd: &mut Command) {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    cmd.creation_flags(CREATE_NO_WINDOW);
}

#[cfg(not(windows))]
fn hide_window(_: &mut Command) {}

/// Met en place, ou à jour, yt-dlp, ffmpeg et deno. `no_window` : sans console, donc sans question.
#[cfg(windows)]
pub fn install(no_window: bool) -> Result<(), String> {
    let mut cmd = Command::new("winget");
    cmd.args(["install", "--exact", "--id", "yt-dlp.yt-dlp", "--source", "winget"]);
    if no_window {
        cmd.args(["--accept-source-agreements", "--accept-package-agreements"])
            .arg("--disable-interactivity")
            .stdin(Stdio::null());
        hide_window(&mut cmd);
    }
    // winget renvoie aussi un code d'erreur quand tout est déjà à jour : seul le résultat compte.
    cmd.status().map_err(|_| {
        "winget est introuvable : installez « Programme d'installation d'application » depuis le \
         Microsoft Store"
    })?;
    check_installed()
}

/// Sans mot de passe : tout va dans le dossier personnel (voir `own_tools`).
#[cfg(not(windows))]
pub fn install(_: bool) -> Result<(), String> {
    let dir = own_tools().ok_or("le dossier personnel est introuvable")?;
    crate::create_dir(&dir)?;
    Command::new("sh")
        .args(["-c", include_str!("installer.sh")])
        .current_dir(&dir)
        .stdin(Stdio::null())
        .status()
        .map_err(|e| format!("sh : {e}"))?;
    check_installed()
}

fn check_installed() -> Result<(), String> {
    Tools::find(true, false)
        .map(|_| ())
        .map_err(|_| "l'installation n'a pas abouti : vérifiez la connexion, puis réessayez".into())
}

/// Programmes que l'application a téléchargés elle-même, sous Linux.
#[cfg(not(windows))]
fn own_tools() -> Option<PathBuf> {
    let home = PathBuf::from(env::var_os("HOME")?);
    Some(home.join(".local").join("share").join("ConvertMP4").join("outils"))
}

/// Dossier de l'exécutable, puis les programmes de `install`, puis PATH, puis dossiers winget
/// (absents du PATH tant que le terminal n'a pas été rouvert).
fn search_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(dir) = env::current_exe().ok().as_deref().and_then(Path::parent) {
        dirs.push(dir.to_path_buf());
    }
    #[cfg(not(windows))]
    dirs.extend(own_tools());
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

fn locate(name: &str, dirs: &[PathBuf]) -> Option<PathBuf> {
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
