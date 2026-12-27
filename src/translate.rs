//! Traduction entièrement locale : Whisper écrit ce qui est dit, Ollama traduit, ffmpeg incruste.

use std::io::{BufRead, BufReader, Read};
use std::net::{SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Stdio};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use serde_json::{Value, json};

use crate::convert::{self, Media};
use crate::tools::{NOT_INSTALLED, Tools};
use crate::{Failure, Stage};

/// Du meilleur au plus léger ; le premier installé est utilisé.
pub(crate) const MODELS: [&str; 2] = ["gemma4:26b", "qwen2.5:7b"];
const OLLAMA: &str = "127.0.0.1:11434";
const BATCH: usize = 12;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Lang {
    French,
    English,
}

impl Lang {
    pub fn parse(code: &str) -> Option<Self> {
        match code.to_ascii_lowercase().as_str() {
            "fr" => Some(Lang::French),
            "en" => Some(Lang::English),
            _ => None,
        }
    }

    pub fn code(self) -> &'static str {
        match self {
            Lang::French => "fr",
            Lang::English => "en",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Lang::French => "français",
            Lang::English => "anglais",
        }
    }

    fn rules(self) -> &'static str {
        match self {
            Lang::French => {
                "Écris « agents IA » et non « AI agents ». \
                 Rends les expressions par leur équivalent français, jamais mot à mot : \
                 « I can't wait » = « j'ai hâte », « unfair advantage » = « une vraie longueur d'avance »."
            }
            Lang::English => "Use natural spoken American English, never word-for-word phrasing.",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
struct Cue {
    from: u64,
    to: u64,
    text: String,
}

/// Le fichier de sous-titres à côté de la vidéo traduite, pour pouvoir le corriger.
pub fn subtitles_of(translated: &Path) -> PathBuf {
    translated.with_extension("srt")
}

/// Crée « nom FR.mp4 » et « nom FR.srt » dans `dir`. Si le .srt existe déjà, il est réutilisé tel
/// quel : on peut donc le corriger puis relancer, seule l'incrustation est refaite.
pub fn translate(
    video: &Path,
    dir: &Path,
    lang: Lang,
    tools: &Tools,
    status: &dyn Fn(Stage),
) -> Result<PathBuf, Failure> {
    // Whisper et Ollama occupent chacun toute la carte graphique : une vidéo à la fois.
    static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());
    let _turn = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    status(Stage::Transcribing(0));

    let run = || -> Result<PathBuf, String> {
        // Le dossier d'un fichier donné sans chemin est vide : c'est le dossier courant.
        let absolute = |p: &Path| {
            let p = if p.as_os_str().is_empty() { Path::new(".") } else { p };
            std::path::absolute(p).map_err(|e| e.to_string())
        };
        let (video, dir) = (absolute(video)?, absolute(dir)?);
        let stem = video.file_stem().unwrap_or_default().to_string_lossy();
        let target = dir.join(format!("{stem} {}.mp4", lang.code().to_uppercase()));
        let subtitles = subtitles_of(&target);

        let media = convert::probe(&video, tools)?;
        let work = WorkDir::new()?;
        if !subtitles.exists() {
            let cues = transcribe(&video, &media, lang, &work.0, tools, status)?;
            let texts = ask_ollama(&cues, lang, &work.0, tools, status)?;
            let limit = if media.is_portrait() { 50 } else { 84 };
            write(&subtitles, &to_srt(&cues, &texts, limit))?;
        }
        std::fs::copy(&subtitles, work.0.join("sous-titres.srt"))
            .map_err(|e| format!("lecture de {} : {e}", subtitles.display()))?;
        convert::burn_subtitles(&video, &target, &media, &work.0, tools, status)?;
        Ok(target)
    };
    run().map_err(|e| {
        if tools.is_cancelled() {
            Failure::Cancelled
        } else if e == NOT_INSTALLED {
            Failure::MissingTools(e)
        } else {
            Failure::Other(e)
        }
    })
}

/// Dossier temporaire supprimé à la fin, même en cas d'erreur.
struct WorkDir(PathBuf);

impl WorkDir {
    fn new() -> Result<Self, String> {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "convertmp4-trad-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        crate::create_dir(&dir)?;
        Ok(WorkDir(dir))
    }
}

impl Drop for WorkDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn write(path: &Path, text: &str) -> Result<(), String> {
    std::fs::write(path, text).map_err(|e| format!("écriture de {} : {e}", path.display()))
}

// --- Whisper ---------------------------------------------------------------------------------

fn transcribe(
    video: &Path,
    media: &Media,
    lang: Lang,
    work: &Path,
    tools: &Tools,
    status: &dyn Fn(Stage),
) -> Result<Vec<Cue>, String> {
    if !media.has_audio() {
        return Err("cette vidéo n'a pas de son : il n'y a rien à traduire".into());
    }
    let (whisper, model) = tools.whisper()?;
    let mut cmd = tools.ffmpeg();
    cmd.arg("-y").arg("-i").arg(video);
    cmd.args(["-map", "0:a:0", "-ac", "1", "-ar", "16000", "-c:a", "pcm_s16le"])
        .args(["-progress", "pipe:1", "-nostats"])
        .arg(work.join("audio.wav"));
    convert::run_ffmpeg(cmd, media.seconds, tools, &|_| {})?;

    let mut cmd = tools.command(&whisper);
    cmd.current_dir(work)
        .arg("--model")
        .arg(model)
        .args(["--file", "audio.wav", "--language", "auto"])
        .args(["--output-json", "--output-file", "texte"])
        .args(["--print-progress", "--suppress-nst"])
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    let mut child = tools
        .spawn(&mut cmd)
        .map_err(|e| format!("impossible de lancer Whisper : {e}"))?;
    let stderr = BufReader::new(child.stderr.take().unwrap());
    for line in stderr.split(b'\n').map_while(Result::ok) {
        if let Some(percent) = whisper_progress(&String::from_utf8_lossy(&line)) {
            status(Stage::Transcribing(percent));
        }
    }
    if !tools.wait(&mut child)?.success() {
        return Err("Whisper n'a pas pu transcrire cette vidéo".into());
    }
    let bytes = std::fs::read(work.join("texte.json"))
        .map_err(|e| format!("transcription illisible : {e}"))?;
    // Un caractère coupé entre deux segments ne doit pas faire échouer toute la lecture.
    let reply = serde_json::from_str(&String::from_utf8_lossy(&bytes))
        .map_err(|e| format!("transcription illisible : {e}"))?;
    let (spoken, cues) = parse_transcription(&reply);
    if cues.is_empty() {
        return Err("aucune parole détectée dans cette vidéo".into());
    }
    if spoken == lang.code() {
        return Err(format!("cette vidéo est déjà en {}", lang.name()));
    }
    Ok(cues)
}

fn whisper_progress(line: &str) -> Option<u32> {
    let value = line.split_once("progress =")?.1;
    value.trim().trim_end_matches('%').trim().parse().ok()
}

fn parse_transcription(reply: &Value) -> (String, Vec<Cue>) {
    let language = reply["result"]["language"].as_str().unwrap_or_default();
    let mut cues: Vec<Cue> = Vec::new();
    for segment in reply["transcription"].as_array().into_iter().flatten() {
        let text = segment["text"].as_str().unwrap_or_default().trim();
        let noise = text.is_empty()
            || (text.starts_with(['[', '(', '♪', '*']) && text.ends_with([']', ')', '♪', '*']));
        let (Some(from), Some(to)) = (
            segment["offsets"]["from"].as_u64(),
            segment["offsets"]["to"].as_u64(),
        ) else {
            continue;
        };
        // Sur un silence ou une musique, Whisper répète parfois la même phrase en boucle.
        let looping = cues.len() >= 2 && cues[cues.len() - 2..].iter().all(|c| c.text == text);
        if !noise && !looping && to > from {
            cues.push(Cue {
                from,
                to,
                text: text.to_string(),
            });
        }
    }
    (language.to_string(), cues)
}

// --- Ollama ----------------------------------------------------------------------------------

/// Service Ollama. S'il tournait déjà on n'y touche pas, sinon on l'arrête à la fin.
struct Server<'a> {
    started: Option<Child>,
    tools: &'a Tools,
}

impl<'a> Server<'a> {
    fn open(tools: &'a Tools) -> Result<Self, String> {
        if is_listening() {
            return Ok(Server {
                started: None,
                tools,
            });
        }
        let mut cmd = tools.command(&tools.ollama()?);
        if let Some(dir) = own_models() {
            cmd.env("OLLAMA_MODELS", dir);
        }
        cmd.arg("serve").stdout(Stdio::null()).stderr(Stdio::null());
        let child = tools
            .spawn(&mut cmd)
            .map_err(|e| format!("impossible de lancer Ollama : {e}"))?;
        let server = Server {
            started: Some(child),
            tools,
        };
        for _ in 0..100 {
            if is_listening() {
                return Ok(server);
            }
            if tools.is_cancelled() {
                break;
            }
            std::thread::sleep(Duration::from_millis(200));
        }
        Err("Ollama ne démarre pas".into())
    }
}

impl Drop for Server<'_> {
    fn drop(&mut self) {
        if let Some(child) = &mut self.started {
            self.tools.stop(child);
        }
    }
}

fn is_listening() -> bool {
    let address: SocketAddr = OLLAMA.parse().unwrap();
    TcpStream::connect_timeout(&address, Duration::from_millis(300)).is_ok()
}

/// Dossier des modèles de l'Ollama installé par l'application ; `None` si on utilise celui de
/// l'utilisateur, ou des modèles déjà présents dans le dossier habituel.
pub(crate) fn own_models() -> Option<PathBuf> {
    let own = crate::install::folder()?;
    let ours = crate::tools::find_ollama().is_none_or(|path| path.starts_with(&own));
    (ours && !usual_models().is_some_and(|dir| has_model(&dir))).then(|| own.join("modeles"))
}

/// Un des modèles est-il déjà sur ce PC ? Sans lancer Ollama.
pub(crate) fn model_installed() -> bool {
    own_models().or_else(usual_models).is_some_and(|dir| has_model(&dir))
}

fn has_model(dir: &Path) -> bool {
    let library = dir.join("manifests").join("registry.ollama.ai").join("library");
    MODELS.iter().any(|name| library.join(name.replace(':', "/")).is_file())
}

fn usual_models() -> Option<PathBuf> {
    let home = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" });
    std::env::var_os("OLLAMA_MODELS")
        .map(PathBuf::from)
        .or_else(|| home.map(|home| PathBuf::from(home).join(".ollama").join("models")))
}

/// Enlève un modèle que l'application avait ajouté à l'Ollama de l'utilisateur.
pub(crate) fn remove_model(model: &str, tools: &Tools) -> Result<(), String> {
    let _server = Server::open(tools)?;
    let mut cmd = tools.command(Path::new("curl"));
    cmd.args(["--silent", "--noproxy", "*", "--request", "DELETE", "--data-binary"])
        .arg(json!({ "model": model }).to_string())
        .arg(format!("http://{OLLAMA}/api/delete"))
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    let mut child = tools.spawn(&mut cmd).map_err(|e| format!("curl : {e}"))?;
    tools.wait(&mut child).map(|_| ())
}

/// Télécharge un modèle avec Ollama ; reprend là où un essai précédent s'est arrêté.
pub(crate) fn pull(
    big: bool,
    tools: &Tools,
    on_bytes: &dyn Fn(u64) -> bool,
) -> Result<(), String> {
    let _server = Server::open(tools)?;
    let body = json!({ "model": MODELS[if big { 0 } else { 1 }] }).to_string();
    let mut cmd = tools.command(Path::new("curl"));
    cmd.args(["--silent", "--no-buffer", "--noproxy", "*", "--data-binary", &body])
        .arg(format!("http://{OLLAMA}/api/pull"))
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let mut child = tools.spawn(&mut cmd).map_err(|e| format!("curl : {e}"))?;
    let mut layers = std::collections::HashMap::new();
    let mut result = Err("le modèle de traduction n'a pas pu être téléchargé".to_string());
    for line in BufReader::new(child.stdout.take().unwrap()).lines().map_while(Result::ok) {
        let Ok(news) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        if let (Some(layer), Some(done)) = (news["digest"].as_str(), news["completed"].as_u64()) {
            // Ollama recommence parfois un morceau : l'avancement affiché ne recule pas.
            let best = layers.entry(layer.to_string()).or_insert(0);
            *best = done.max(*best);
        }
        if news["status"] == "success" {
            result = Ok(());
        }
        if !on_bytes(layers.values().sum()) {
            tools.stop(&mut child);
            return result;
        }
    }
    tools.wait(&mut child)?;
    result
}

struct Chat<'a> {
    model: &'static str,
    system: String,
    work: &'a Path,
    tools: &'a Tools,
}

impl Chat<'_> {
    fn ask(&self, prompt: &str) -> Result<String, String> {
        let mut body = json!({
            "model": self.model,
            "stream": false,
            "options": { "temperature": 0.2, "num_ctx": 8192 },
            "messages": [
                { "role": "system", "content": self.system },
                { "role": "user", "content": prompt },
            ],
        });
        if self.model.starts_with("gemma4") {
            body["think"] = json!(false);
        }
        // Le premier appel charge le modèle et peut échouer si la mémoire se libère tout juste.
        let mut last = String::new();
        for _ in 0..2 {
            let reply = post(self.tools, self.work, "/api/chat", Some(&body))?;
            match reply["message"]["content"].as_str() {
                Some(content) => return Ok(content.to_string()),
                None => last = reply["error"].as_str().unwrap_or("réponse vide").to_string(),
            }
        }
        Err(format!("Ollama : {last}"))
    }
}

fn post(tools: &Tools, work: &Path, path: &str, body: Option<&Value>) -> Result<Value, String> {
    let mut cmd = tools.command(Path::new("curl"));
    cmd.current_dir(work)
        .args(["--silent", "--show-error", "--noproxy", "*", "--max-time", "900"]);
    if let Some(body) = body {
        write(&work.join("demande.json"), &body.to_string())?;
        cmd.args(["--header", "Content-Type: application/json"])
            .args(["--data-binary", "@demande.json"]);
    }
    cmd.arg(format!("http://{OLLAMA}{path}"))
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let mut child = tools.spawn(&mut cmd).map_err(|e| format!("curl : {e}"))?;
    let mut bytes = Vec::new();
    let _ = child.stdout.take().unwrap().read_to_end(&mut bytes);
    tools.wait(&mut child)?;
    serde_json::from_slice(&bytes).map_err(|_| "Ollama ne répond pas".into())
}

fn ask_ollama(
    cues: &[Cue],
    lang: Lang,
    work: &Path,
    tools: &Tools,
    status: &dyn Fn(Stage),
) -> Result<Vec<String>, String> {
    status(Stage::Translating(0));
    let _server = Server::open(tools)?;
    let installed = post(tools, work, "/api/tags", None)?;
    let model = MODELS
        .into_iter()
        .find(|name| {
            let models = installed["models"].as_array();
            models.is_some_and(|m| m.iter().any(|m| m["name"] == *name))
        })
        .ok_or(NOT_INSTALLED)?;

    let mut chat = Chat {
        model,
        system: "Tu prépares la traduction des sous-titres d'une vidéo.".into(),
        work,
        tools,
    };
    // Une consigne commune évite de passer de « tu » à « vous » ou de changer de vocabulaire
    // d'un paquet de phrases à l'autre.
    let sample: String = cues.iter().take(60).map(|c| c.text.as_str()).collect::<Vec<_>>().join(" ");
    let notes = chat.ask(&format!(
        "Voici le début de la transcription :\n{sample}\n\n\
         Rédige une fiche de 6 lignes au plus pour la traduire en {} :\n\
         - sujet et ton ;\n\
         - si la langue cible distingue tu et vous : lequel employer pour s'adresser au spectateur, \
         un seul choix valable du début à la fin ;\n\
         - noms propres et noms de produits à garder tels quels, avec leur bonne orthographe ;\n\
         - termes techniques à garder, seulement s'ils n'ont pas d'équivalent courant dans la langue \
         cible.",
        lang.name()
    ))?;
    chat.system = format!(
        "Tu es traducteur professionnel de sous-titres. Tu traduis vers le {target}, dans une langue \
         naturelle et orale, concise mais sans rien omettre.\n{rules}\n\
         Un segment peut être un bout de phrase : traduis seulement ce bout, sans avancer ni répéter \
         le contenu des voisins, de sorte que l'ensemble se lise bien.\n\
         Respecte cette fiche :\n{notes}\n\n\
         Réponds avec une ligne par segment, au format exact « numéro|traduction », sans rien d'autre.",
        target = lang.name(),
        rules = lang.rules(),
    );

    let mut done: Vec<String> = Vec::with_capacity(cues.len());
    for (n, batch) in cues.chunks(BATCH).enumerate() {
        let first = n * BATCH;
        let before = done[first.saturating_sub(4)..].join(" ");
        let numbered: Vec<String> = batch
            .iter()
            .enumerate()
            .map(|(i, cue)| format!("{}|{}", first + i, cue.text))
            .collect();
        let reply = chat.ask(&batch_prompt(&before, &numbered.join("\n")))?;
        let mut lines = parse_lines(&reply, first, batch.len());
        for (i, line) in lines.iter_mut().enumerate() {
            if line.is_none() {
                let reply = chat.ask(&batch_prompt(&before, &numbered[i]))?;
                *line = parse_lines(&reply, first + i, 1).remove(0);
            }
        }
        for (line, cue) in lines.into_iter().zip(batch) {
            done.push(line.unwrap_or_else(|| cue.text.clone()));
        }
        status(Stage::Translating((done.len() * 100 / cues.len()) as u32));
    }
    if lang == Lang::French {
        for (i, wanted) in odd_address(&done) {
            let reply = chat.ask(&format!(
                "Cette ligne n'emploie pas « {wanted} » comme le reste de la vidéo. Réécris-la en \
                 t'adressant au spectateur avec « {wanted} », sans changer le sens :\n{i}|{}",
                done[i]
            ))?;
            if let Some(line) = parse_lines(&reply, i, 1).remove(0) {
                done[i] = line;
            }
        }
    }
    Ok(done)
}

/// Lignes qui disent « vous » quand presque toutes les autres disent « tu », ou l'inverse,
/// avec la forme attendue. Rien si la vidéo mélange vraiment les deux (dialogues, entretiens).
fn odd_address(lines: &[String]) -> Vec<(usize, &'static str)> {
    let using = |words: &[&str]| -> Vec<usize> {
        let says = |line: &String| {
            line.to_lowercase()
                .split(|c: char| !c.is_alphabetic())
                .any(|word| words.contains(&word))
        };
        (0..lines.len()).filter(|i| says(&lines[*i])).collect()
    };
    let tu = using(&["tu", "te", "toi", "ton", "ta", "tes"]);
    let vous = using(&["vous", "votre", "vos"]);
    let (odd, main, wanted) = if tu.len() > vous.len() {
        (vous, tu, "tu")
    } else {
        (tu, vous, "vous")
    };
    if odd.len() * 8 > main.len() {
        return Vec::new();
    }
    odd.into_iter().map(|i| (i, wanted)).collect()
}

fn batch_prompt(before: &str, segments: &str) -> String {
    if before.is_empty() {
        format!("Segments :\n{segments}")
    } else {
        format!("Déjà traduit juste avant (ne pas répéter) :\n{before}\n\nSegments :\n{segments}")
    }
}

/// Lit « numéro|texte » ; `None` pour chaque numéro absent de la réponse.
fn parse_lines(reply: &str, first: usize, count: usize) -> Vec<Option<String>> {
    let mut lines = vec![None; count];
    for line in reply.lines() {
        let Some((number, text)) = line.split_once('|') else {
            continue;
        };
        let index = number.trim().parse::<usize>().ok().and_then(|n| n.checked_sub(first));
        if let Some(slot) = index.and_then(|i| lines.get_mut(i))
            && !text.trim().is_empty()
        {
            *slot = Some(text.trim().to_string());
        }
    }
    lines
}

// --- Sous-titres -----------------------------------------------------------------------------

fn to_srt(cues: &[Cue], texts: &[String], limit: usize) -> String {
    let mut out = String::new();
    let mut number = 0;
    for (cue, text) in cues.iter().zip(texts) {
        let parts = split(text, limit);
        let total: usize = parts.iter().map(|p| p.chars().count()).sum();
        let mut from = cue.from;
        for (i, part) in parts.iter().enumerate() {
            // Chaque morceau reste affiché en proportion de sa longueur.
            let share = (cue.to - cue.from) * part.chars().count() as u64 / total.max(1) as u64;
            let to = if i + 1 == parts.len() { cue.to } else { from + share };
            number += 1;
            out += &format!("{number}\n{} --> {}\n{part}\n\n", stamp(from), stamp(to));
            from = to;
        }
    }
    out
}

fn stamp(ms: u64) -> String {
    let (s, ms) = (ms / 1000, ms % 1000);
    format!("{:02}:{:02}:{:02},{ms:03}", s / 3600, s / 60 % 60, s % 60)
}

/// Coupe un texte trop long en morceaux équilibrés, là où la lecture reste naturelle.
fn split(text: &str, limit: usize) -> Vec<String> {
    let words: Vec<&str> = text.split_whitespace().collect();
    let length = |w: &[&str]| w.iter().map(|x| x.chars().count() + 1).sum::<usize>().max(1) - 1;
    let total = length(&words);
    if total <= limit || words.len() < 2 {
        return vec![words.join(" ")];
    }
    let ideal = total / total.div_ceil(limit);
    let best = (1..words.len())
        .filter(|at| length(&words[..*at]) <= limit)
        .min_by_key(|at| {
            let (previous, next) = (words[at - 1], words[*at]);
            let mut cost = length(&words[..*at]).abs_diff(ideal) as i64;
            if previous.ends_with([',', ';', ':', '.', '!', '?', '…']) {
                cost -= 20;
            }
            // Ni article en fin de ligne (« les / agents »), ni sigle isolé (« agents / IA »).
            if previous.chars().count() <= 3 && !previous.ends_with(',') {
                cost += 15;
            }
            if next.chars().count() <= 4 && next.chars().all(|c| !c.is_lowercase()) {
                cost += 15;
            }
            cost
        })
        .unwrap_or(1);
    let mut parts = vec![words[..best].join(" ")];
    parts.extend(split(&words[best..].join(" "), limit));
    parts
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_whisper_output() {
        let line = "whisper_print_progress_callback: progress =  35%\r";
        assert_eq!(whisper_progress(line), Some(35));
        let segment = |from: u64, text: &str| json!({"offsets": {"from": from, "to": from + 10}, "text": text});
        let (lang, cues) = parse_transcription(&json!({
            "result": {"language": "en"},
            "transcription": [
                segment(0, " Hi."), segment(10, " [Music]"), segment(20, ""),
                segment(30, "Bye."), segment(40, "Bye."), segment(50, "Bye."), segment(60, "Bye.")
            ]
        }));
        assert_eq!(lang, "en");
        assert_eq!(cues.len(), 3);
        assert_eq!(cues[0].text, "Hi.");
    }

    #[test]
    fn missing_lines_are_reported() {
        let reply = "Voici :\n12|Bonjour\n 14 | a | b\n99|hors sujet\n13|";
        let lines = parse_lines(reply, 12, 3);
        assert_eq!(lines, [Some("Bonjour".into()), None, Some("a | b".into())]);
    }

    #[test]
    fn finds_the_odd_form_of_address() {
        let mut lines = vec!["Tu verras.".to_string(); 9];
        lines.push("Je vais tout vous simplifier.".into());
        assert_eq!(odd_address(&lines), [(9, "tu")]);
        lines.extend(vec!["C'est pour vous.".to_string(); 3]);
        assert_eq!(odd_address(&lines), []);
        assert_eq!(odd_address(&["Bonjour.".to_string()]), []);
    }

    #[test]
    fn splits_where_it_reads_well() {
        assert_eq!(split("court", 84), ["court"]);
        let text = "On peut tous s'accorder à dire que savoir utiliser les agents IA sera \
                    probablement la compétence la plus importante en 2027.";
        let parts = split(text, 84);
        assert_eq!(parts.join(" "), text);
        assert_eq!(parts.len(), 2);
        assert!(!parts[0].ends_with("agents") && !parts[0].ends_with("les"));
        assert_eq!(split(&"x".repeat(200), 84).len(), 1);
    }

    #[test]
    fn srt_keeps_the_timing() {
        let cue = Cue { from: 3_723_004, to: 3_725_004, text: String::new() };
        let srt = to_srt(&[cue], &["aaaa, bbbb".into()], 6);
        assert_eq!(
            srt,
            "1\n01:02:03,004 --> 01:02:04,115\naaaa,\n\n2\n01:02:04,115 --> 01:02:05,004\nbbbb\n\n"
        );
    }
}
