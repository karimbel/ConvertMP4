//! Installe l'application elle-même pour l'utilisateur du PC, sans compte administrateur, et la
//! désinstalle. Le même exécutable fait tout : lancé hors de son dossier, il propose de
//! s'installer ; lancé avec « --uninstall », il se retire.

use std::path::{Path, PathBuf};

use crate::install;

pub const UNINSTALL: &str = "--uninstall";

/// L'exécutable une fois installé.
pub fn installed_exe() -> Option<PathBuf> {
    let name = format!("ConvertMP4{}", std::env::consts::EXE_SUFFIX);
    Some(home()?.join(name))
}

/// Cet exécutable est-il celui qui est installé ?
pub fn running_installed() -> bool {
    let real = |path: PathBuf| path.canonicalize().ok();
    let here = std::env::current_exe().ok().and_then(real);
    here.is_some() && here == installed_exe().and_then(real)
}

pub fn install_app() -> Result<(), String> {
    let exe = installed_exe().ok_or("le dossier personnel est introuvable")?;
    let dir = exe.parent().unwrap_or(&exe);
    crate::create_dir(dir)?;
    install::adopt()?;
    let failed = |e: std::io::Error| {
        format!("écriture de {} (ConvertMP4 est-il déjà ouvert ?) : {e}", exe.display())
    };
    let bytes = std::env::current_exe().and_then(std::fs::read).map_err(failed)?;
    let temp = exe.with_extension("partiel");
    std::fs::write(&temp, bytes).map_err(failed)?;
    install::make_executable(&temp)?;
    std::fs::rename(&temp, &exe).map_err(|e| {
        let _ = std::fs::remove_file(&temp);
        failed(e)
    })?;
    register(&exe)
}

/// Retire l'application et les outils cochés. Les vidéos ne sont jamais touchées.
pub fn uninstall(parts: [bool; 3]) -> Result<(), String> {
    install::remove(parts)?;
    unregister();
    if let Some(exe) = installed_exe() {
        // Le programme en cours ne peut pas s'effacer lui-même sous Windows : voir `erase_later`.
        if !cfg!(windows) || !running_installed() {
            let _ = std::fs::remove_file(&exe);
        }
        if let Some(dir) = exe.parent() {
            let _ = std::fs::remove_dir(dir);
        }
    }
    install::forget();
    Ok(())
}

/// Ouvre la version installée ; `video` : le lien ou le fichier en attente.
pub fn open_installed(video: &str) {
    let Some(exe) = installed_exe() else {
        return;
    };
    let mut cmd = std::process::Command::new(&exe);
    if !video.is_empty() {
        cmd.arg(video);
    }
    if let Some(dir) = exe.parent() {
        cmd.current_dir(dir);
    }
    let _ = cmd.spawn();
}

#[cfg(windows)]
pub use windows::erase_later;
#[cfg(windows)]
use windows::{home, register, unregister};

#[cfg(windows)]
mod windows {
    use super::*;
    use std::os::windows::process::CommandExt;

    const KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\ConvertMP4";

    pub(super) fn home() -> Option<PathBuf> {
        let local = std::env::var_os("LOCALAPPDATA")?;
        Some(PathBuf::from(local).join("Programs").join("ConvertMP4"))
    }

    fn shortcut() -> Option<PathBuf> {
        let menu = PathBuf::from(std::env::var_os("APPDATA")?).join(r"Microsoft\Windows\Start Menu");
        Some(menu.join("Programs").join("ConvertMP4.lnk"))
    }

    /// Menu Démarrer, et liste des applications installées dans les paramètres de Windows.
    pub(super) fn register(exe: &Path) -> Result<(), String> {
        let icon = exe.with_file_name("ConvertMP4.ico");
        std::fs::write(&icon, include_bytes!("../assets/icone.ico")).map_err(|e| e.to_string())?;
        if let Some(link) = shortcut() {
            let _ = install::quiet(install::system(r"WindowsPowerShell\v1.0\powershell"))
                .args(["-NoProfile", "-NonInteractive", "-Command"])
                .arg(
                    "$s = (New-Object -ComObject WScript.Shell).CreateShortcut($env:CMP4_LINK); \
                     $s.TargetPath = $env:CMP4_EXE; $s.IconLocation = $env:CMP4_ICON; $s.Save()",
                )
                .env("CMP4_LINK", link)
                .env("CMP4_EXE", exe)
                .env("CMP4_ICON", &icon)
                .status();
        }
        let exe = exe.display();
        let values = [
            ("DisplayName", "ConvertMP4".to_string()),
            ("DisplayVersion", env!("CARGO_PKG_VERSION").to_string()),
            ("Publisher", "karimbel".to_string()),
            ("DisplayIcon", icon.display().to_string()),
            ("URLInfoAbout", "https://github.com/karimbel/ConvertMP4".to_string()),
            ("UninstallString", format!("\"{exe}\" {UNINSTALL}")),
        ];
        for (name, value) in values {
            add(name, "REG_SZ", &value)?;
        }
        add("NoModify", "REG_DWORD", "1")?;
        add("NoRepair", "REG_DWORD", "1")
    }

    fn add(name: &str, kind: &str, value: &str) -> Result<(), String> {
        let status = install::quiet(install::system("reg"))
            .args(["add", KEY, "/f", "/v", name, "/t", kind, "/d", value])
            .status();
        let done = status.is_ok_and(|status| status.success());
        done.then_some(()).ok_or_else(|| "Windows a refusé d'enregistrer l'application".into())
    }

    pub(super) fn unregister() {
        let _ = install::quiet(install::system("reg")).args(["delete", KEY, "/f"]).status();
        if let Some(link) = shortcut() {
            let _ = std::fs::remove_file(link);
        }
        if let Some(exe) = installed_exe() {
            let _ = std::fs::remove_file(exe.with_file_name("ConvertMP4.ico"));
        }
    }

    /// Une fois la fenêtre fermée : efface l'exécutable, puis son dossier s'il est vide.
    pub fn erase_later() {
        let Some(exe) = installed_exe().filter(|_| running_installed()) else {
            return;
        };
        let dir = exe.parent().unwrap_or(&exe).display().to_string();
        let _ = install::quiet(install::system("cmd"))
            .current_dir(std::env::temp_dir())
            .raw_arg(format!(
                "/d /c ping -n 4 127.0.0.1 & del /f /q \"{}\" & rmdir \"{dir}\"",
                exe.display()
            ))
            .spawn();
    }
}

#[cfg(not(windows))]
pub use linux::erase_later;
#[cfg(not(windows))]
use linux::{home, register, unregister};

#[cfg(not(windows))]
mod linux {
    use super::*;

    fn share() -> Option<PathBuf> {
        Some(PathBuf::from(std::env::var_os("HOME")?).join(".local").join("share"))
    }

    pub(super) fn home() -> Option<PathBuf> {
        Some(share()?.join("ConvertMP4").join("application"))
    }

    fn entry() -> Option<PathBuf> {
        Some(share()?.join("applications").join("convertmp4.desktop"))
    }

    /// Menu des applications ; « Désinstaller » est dans le clic droit.
    pub(super) fn register(exe: &Path) -> Result<(), String> {
        let icon = exe.with_file_name("icone.png");
        std::fs::write(&icon, include_bytes!("../assets/icone.png")).map_err(|e| e.to_string())?;
        let entry = entry().ok_or("le dossier personnel est introuvable")?;
        crate::create_dir(entry.parent().unwrap_or(&entry))?;
        let (exe, icon) = (exe.display(), icon.display());
        let text = format!(
            "[Desktop Entry]\nType=Application\nName=ConvertMP4\n\
             Comment=Convertit et traduit les vidéos des réseaux sociaux\n\
             Exec=\"{exe}\" %u\nIcon={icon}\nCategories=AudioVideo;\nActions=desinstaller;\n\n\
             [Desktop Action desinstaller]\nName=Désinstaller\nExec=\"{exe}\" {UNINSTALL}\n"
        );
        std::fs::write(&entry, text).map_err(|e| format!("{} : {e}", entry.display()))
    }

    pub(super) fn unregister() {
        if let Some(entry) = entry() {
            let _ = std::fs::remove_file(entry);
        }
        if let Some(exe) = installed_exe() {
            let _ = std::fs::remove_file(exe.with_file_name("icone.png"));
        }
    }

    /// Un programme peut s'effacer pendant qu'il tourne : `uninstall` l'a déjà fait.
    pub fn erase_later() {}
}
