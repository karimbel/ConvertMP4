use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use crate::Stage;
use crate::args::has_extension;
use crate::tools::Tools;

#[derive(Debug, Default, PartialEq)]
pub(crate) struct Media {
    video: Option<String>,
    pix_fmt: String,
    audio: Option<String>,
    pub(crate) seconds: f64,
    width: u32,
    height: u32,
    /// Débit du fichier entier, en bits par seconde (0 : inconnu).
    rate: f64,
}

/// X refuse les fichiers de plus de 512 Mo ; on garde une marge.
const MAX_BITS: f64 = 495e6 * 8.0;

impl Media {
    pub(crate) fn has_audio(&self) -> bool {
        self.audio.is_some()
    }

    pub(crate) fn is_portrait(&self) -> bool {
        self.height > self.width
    }

    fn video_ok(&self) -> bool {
        self.video.as_deref() == Some("h264")
            && matches!(self.pix_fmt.as_str(), "yuv420p" | "yuvj420p")
    }

    fn audio_ok(&self) -> bool {
        matches!(self.audio.as_deref(), None | Some("aac" | "mp3"))
    }

    /// Débit à ne pas dépasser en réencodant l'image, en bits par seconde.
    fn max_rate(&self) -> Option<u64> {
        // Au-delà du double de l'original, le fichier grossit sans gain visible.
        // Les formats plus récents que H.264 en disent plus avec moins.
        let times = if self.video.as_deref() == Some("h264") { 2.0 } else { 3.0 };
        let useful = (self.rate > 0.0).then(|| (self.rate * times).max(1e6));
        // Une vidéo trop longue pour tenir dans la limite de X garde plutôt une belle image.
        let decent = self.width as f64 * self.height as f64 * 1.2;
        let for_x = (self.seconds > 0.0)
            .then(|| MAX_BITS / self.seconds - 256e3)
            .filter(|rate| *rate >= decent);
        useful.into_iter().chain(for_x).reduce(f64::min).map(|rate| rate as u64)
    }
}

/// Vérifie un fichier téléchargé et ne le convertit que si nécessaire.
pub fn ensure_compatible(
    file: &Path,
    tools: &Tools,
    status: &dyn Fn(Stage),
) -> Result<PathBuf, String> {
    let media = probe(file, tools)?;
    if has_extension(file, "mp4") && media.video_ok() && media.audio_ok() {
        return Ok(file.to_path_buf());
    }
    let target = file.with_extension("mp4");
    convert(file, &target, &media, tools, status)?;
    if target != file {
        let _ = std::fs::remove_file(file);
    }
    Ok(target)
}

/// Convertit un fichier local sans toucher à l'original.
pub fn to_mp4(
    source: &Path,
    target: &Path,
    tools: &Tools,
    status: &dyn Fn(Stage),
) -> Result<(), String> {
    let media = probe(source, tools)?;
    convert(source, target, &media, tools, status)
}

/// Premier nom libre : « x.mp4 », puis « x (1).mp4 »... Rien n'est jamais écrasé.
pub fn free_target(source: &Path, dir: &Path, reserved: &[PathBuf]) -> PathBuf {
    let stem = source.file_stem().unwrap_or_default().to_string_lossy();
    let mut target = dir.join(format!("{stem}.mp4"));
    let mut n = 1;
    while target.exists() || reserved.contains(&target) {
        target = dir.join(format!("{stem} ({n}).mp4"));
        n += 1;
    }
    target
}

fn convert(
    source: &Path,
    target: &Path,
    media: &Media,
    tools: &Tools,
    status: &dyn Fn(Stage),
) -> Result<(), String> {
    if media.video.is_none() {
        return Err(format!("{} ne contient pas de vidéo", source.display()));
    }
    write_then_rename(target, |temp| {
        let copy = media.video_ok();
        let encoder = if copy { "copy" } else { tools.encoder() };
        let filter = (!copy).then_some("scale=trunc(iw/2)*2:trunc(ih/2)*2,format=yuv420p");
        with_cpu_fallback(encoder, |encoder| {
            status(Stage::Converting(0));
            let cmd = mp4_command(source, temp, media, encoder, filter, tools);
            run_ffmpeg(cmd, media.seconds, tools, &|p| status(Stage::Converting(p)))
        })
    })
}

/// Incruste `work/sous-titres.srt` dans l'image.
pub(crate) fn burn_subtitles(
    source: &Path,
    target: &Path,
    media: &Media,
    work: &Path,
    tools: &Tools,
    status: &dyn Fn(Stage),
) -> Result<(), String> {
    let filter = format!(
        "scale=trunc(iw/2)*2:trunc(ih/2)*2,subtitles=sous-titres.srt:force_style='{}',format=yuv420p",
        subtitle_style(media)
    );
    write_then_rename(target, |temp| {
        with_cpu_fallback(tools.encoder(), |encoder| {
            status(Stage::Burning(0));
            let mut cmd = mp4_command(source, temp, media, encoder, Some(&filter), tools);
            cmd.current_dir(work);
            run_ffmpeg(cmd, media.seconds, tools, &|p| status(Stage::Burning(p)))
        })
    })
}

/// Tailles dans le repère de libass : 384 × 288, quelle que soit la vidéo.
/// Le bandeau sombre garde le texte lisible par-dessus celui de l'image.
fn subtitle_style(media: &Media) -> String {
    let (size, margin) = if media.is_portrait() {
        // Plus haut en vertical : le bas est couvert par les boutons des réseaux sociaux.
        let pixels = media.width as f64 * 0.062;
        ((pixels * 288.0 / media.height as f64).round().max(6.0), 48)
    } else {
        (15.0, 14)
    };
    format!(
        "FontName=Arial,FontSize={size},Bold=1,BorderStyle=4,Outline=0,Shadow=2,\
         BackColour=&H50000000,MarginV={margin},MarginL=30,MarginR=30"
    )
}

/// Écrit à côté puis renomme : jamais de MP4 à moitié écrit sous le nom final.
fn write_then_rename(
    target: &Path,
    write: impl FnOnce(&Path) -> Result<(), String>,
) -> Result<(), String> {
    let temp = target.with_extension("partiel.mp4");
    write(&temp)
        .and_then(|()| {
            std::fs::rename(&temp, target).map_err(|e| {
                format!("écriture de {} (fichier ouvert ailleurs ?) : {e}", target.display())
            })
        })
        .inspect_err(|_| {
            let _ = std::fs::remove_file(&temp);
        })
}

/// La carte graphique peut refuser un format ou être saturée : le processeur prend le relais.
fn with_cpu_fallback(
    encoder: &str,
    run: impl Fn(&str) -> Result<(), String>,
) -> Result<(), String> {
    match run(encoder) {
        Err(_) if !matches!(encoder, "copy" | "libx264") => run("libx264"),
        result => result,
    }
}

fn mp4_command(
    source: &Path,
    temp: &Path,
    media: &Media,
    encoder: &str,
    filter: Option<&str>,
    tools: &Tools,
) -> Command {
    let mut cmd = tools.ffmpeg();
    cmd.arg("-y").arg("-i").arg(source);
    // V majuscule : ignore les pochettes ; dimensions paires exigées par H.264.
    cmd.args(["-map", "0:V:0", "-map", "0:a:0?", "-c:v", encoder]);
    if let Some(filter) = filter {
        cmd.args(["-vf", filter]);
    }
    let max_rate = media.max_rate();
    match encoder {
        "libx264" => cmd.args(["-preset", "veryfast", "-crf", "20"]),
        "h264_nvenc" => cmd.args(["-preset", "p4", "-rc", "vbr", "-cq", "21", "-b:v", "0"]),
        // Intel et AMD ne plafonnent pas une qualité constante : on vise un débit moyen.
        "h264_qsv" | "h264_amf" if let Some(rate) = max_rate => {
            if encoder == "h264_amf" {
                cmd.args(["-rc", "vbr_peak"]);
            }
            cmd.args(["-b:v", &(rate * 3 / 4).to_string()])
        }
        "h264_qsv" => cmd.args(["-global_quality", "21"]),
        "h264_amf" => cmd.args(["-rc", "cqp", "-qp_i", "20", "-qp_p", "22"]),
        _ => &mut cmd,
    };
    if encoder != "copy"
        && let Some(rate) = max_rate
    {
        cmd.args(["-maxrate", &rate.to_string(), "-bufsize", &(rate * 2).to_string()]);
    }
    if media.audio_ok() {
        cmd.args(["-c:a", "copy"]);
    } else {
        cmd.args(["-c:a", "aac", "-b:a", "192k"]);
    }
    cmd.args(["-movflags", "+faststart", "-progress", "pipe:1", "-nostats"])
        .arg(temp);
    cmd
}

/// Lance une commande ffmpeg qui contient « -progress pipe:1 ».
pub(crate) fn run_ffmpeg(
    mut cmd: Command,
    seconds: f64,
    tools: &Tools,
    on_percent: &dyn Fn(u32),
) -> Result<(), String> {
    cmd.stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = tools
        .spawn(&mut cmd)
        .map_err(|e| format!("impossible de lancer ffmpeg : {e}"))?;
    let stdout = child.stdout.take().unwrap();
    let mut stderr = child.stderr.take().unwrap();
    let errors = std::thread::scope(|scope| {
        let errors = scope.spawn(move || {
            let mut bytes = Vec::new();
            let _ = stderr.read_to_end(&mut bytes);
            String::from_utf8_lossy(&bytes).into_owned()
        });
        for line in BufReader::new(stdout).lines().map_while(Result::ok) {
            if let Some(percent) = parse_progress(&line, seconds) {
                on_percent(percent);
            }
        }
        errors.join().unwrap_or_default()
    });
    let exit = tools.wait(&mut child)?;
    if exit.success() {
        Ok(())
    } else {
        let reason = errors.lines().rev().find(|l| !l.trim().is_empty());
        Err(format!("ffmpeg : {}", reason.unwrap_or("échec sans message")))
    }
}

fn parse_progress(line: &str, seconds: f64) -> Option<u32> {
    let micros: f64 = line.strip_prefix("out_time_us=")?.trim().parse().ok()?;
    (seconds > 0.0).then(|| (micros / 1e6 / seconds * 100.0).clamp(0.0, 100.0) as u32)
}

pub(crate) fn probe(file: &Path, tools: &Tools) -> Result<Media, String> {
    let out = tools
        .ffprobe()
        .args(["-v", "error", "-of", "compact", "-show_entries"])
        .arg("stream=codec_type,codec_name,pix_fmt,width,height:stream_disposition=attached_pic:format=duration,bit_rate")
        .arg(file)
        .output()
        .map_err(|e| format!("impossible de lancer ffprobe : {e}"))?;
    if !out.status.success() {
        return Err(format!("{} n'est pas une vidéo lisible", file.display()));
    }
    Ok(parse_probe(&String::from_utf8_lossy(&out.stdout)))
}

fn parse_probe(text: &str) -> Media {
    let mut media = Media::default();
    for line in text.lines() {
        let field = |key: &str| {
            line.split('|')
                .find_map(|part| part.strip_prefix(key)?.strip_prefix('='))
                .map(str::trim)
        };
        if line.starts_with("format|") {
            media.seconds = field("duration").and_then(|d| d.parse().ok()).unwrap_or(0.0);
            media.rate = field("bit_rate").and_then(|r| r.parse().ok()).unwrap_or(0.0);
        } else if line.starts_with("stream|") {
            let codec = field("codec_name").unwrap_or("inconnu").to_string();
            match field("codec_type") {
                Some("video")
                    if media.video.is_none() && field("disposition:attached_pic") != Some("1") =>
                {
                    media.video = Some(codec);
                    media.pix_fmt = field("pix_fmt").unwrap_or_default().to_string();
                    let size = |key| field(key).and_then(|v| v.parse().ok()).unwrap_or(0);
                    (media.width, media.height) = (size("width"), size("height"));
                }
                Some("audio") if media.audio.is_none() => media.audio = Some(codec),
                _ => {}
            }
        }
    }
    media
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn probe_skips_cover_art() {
        let media = parse_probe(
            "stream|codec_name=mjpeg|codec_type=video|pix_fmt=yuvj420p|disposition:attached_pic=1\r\n\
             stream|codec_name=vp9|codec_type=video|pix_fmt=yuv420p|disposition:attached_pic=0\r\n\
             stream|codec_name=opus|codec_type=audio|disposition:attached_pic=0\r\n\
             format|duration=12.500000|bit_rate=900000\r\n",
        );
        assert_eq!(media.video.as_deref(), Some("vp9"));
        assert_eq!(media.audio.as_deref(), Some("opus"));
        assert_eq!(media.seconds, 12.5);
        assert_eq!(media.rate, 900_000.0);
        assert!(!media.video_ok() && !media.audio_ok());
    }

    #[test]
    fn subtitles_are_smaller_on_vertical_videos() {
        let media = |width, height| Media { width, height, ..Media::default() };
        assert!(subtitle_style(&media(1920, 1080)).contains("FontSize=15,"));
        assert!(subtitle_style(&media(576, 1024)).contains("FontSize=10,"));
    }

    #[test]
    fn size_stays_reasonable() {
        let media = |seconds, rate, height| Media {
            video: Some("h264".into()),
            seconds,
            rate,
            width: height * 16 / 9,
            height,
            ..Media::default()
        };
        // Pas plus du double de l'original.
        assert_eq!(media(714.0, 1.4e6, 720).max_rate(), Some(2_800_000));
        // 11 minutes très détaillées : le fichier tient quand même sous 512 Mo.
        let rate = media(714.0, 20e6, 1080).max_rate().unwrap() as f64;
        assert!((rate + 256e3) * 714.0 / 8.0 < 500e6 && rate > 5e6);
        // Deux heures : l'image passe avant la limite.
        assert_eq!(media(7200.0, 2e6, 1080).max_rate(), Some(4_000_000));
        // Rien de connu : pas de plafond.
        assert_eq!(media(0.0, 0.0, 1080).max_rate(), None);
    }

    #[test]
    fn ten_bit_h264_is_not_compatible() {
        let line = "stream|codec_name=h264|codec_type=video|pix_fmt=";
        assert!(parse_probe(&format!("{line}yuv420p")).video_ok());
        assert!(!parse_probe(&format!("{line}yuv420p10le")).video_ok());
    }

    #[test]
    fn progress_is_a_percentage() {
        assert_eq!(parse_progress("out_time_us=5000000", 10.0), Some(50));
        assert_eq!(parse_progress("out_time_us=N/A", 10.0), None);
        assert_eq!(parse_progress("out_time_us=5000000", 0.0), None);
    }

    #[test]
    fn target_never_overwrites() {
        let dir = Path::new("dossier-inexistant");
        let first = free_target(Path::new("a.webm"), dir, &[]);
        assert_eq!(first, dir.join("a.mp4"));
        let second = free_target(Path::new("a.mkv"), dir, &[first]);
        assert_eq!(second, dir.join("a (1).mp4"));
    }
}
