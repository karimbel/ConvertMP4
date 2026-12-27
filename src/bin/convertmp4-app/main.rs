//! La fenêtre : une cassette VHS où l'on insère un lien.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod cassette;
mod size;

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use convertmp4::args::{Options, is_url};
use convertmp4::tools::Tools;
use convertmp4::translate::{Lang, subtitles_of, translate};
use convertmp4::update::{Status, Updates};
use convertmp4::{Failure, Stage, convert_link, default_output_dir, install, setup};
use eframe::egui::epaint::text::VariationCoords;
use eframe::egui::text::{LayoutJob, TextFormat, TextWrapping};
use eframe::egui::{
    self, Color32, Event, FontData, FontDefinitions, FontFamily, FontId, FontTweak, Frame, Rect,
    Sense, Stroke, TextStyle, pos2, vec2,
};

use cassette::{INK, Kind, Pictures, RED, Reels};
use size::Resizer;

/// Les licences des bibliothèques incluses accompagnent le programme, livré seul.
#[used]
static LICENCES: &str = include_str!("../../../distribution/LICENCES-TIERS.txt");

/// Vérifie d'abord ce qui est déjà installé, et propose le reste.
fn first_state() -> State {
    let installed = setup::running_installed();
    // « Sans installer » : l'application reste portable, la question n'est posée qu'une fois.
    if !installed && install::already_offered() && setup::installed_exe().is_none_or(|exe| !exe.exists())
    {
        return State::Idle;
    }
    let setup = Setup::new(None, None);
    let missing = setup.plan.sizes;
    let ask = missing[0] > 0 || (missing != [0; 3] && !install::already_offered());
    if !installed || ask { State::Install(setup) } else { State::Idle }
}

fn main() -> eframe::Result {
    let running: Arc<Mutex<Option<Arc<Tools>>>> = Arc::default();
    let argument = std::env::args().nth(1).unwrap_or_default();
    let uninstalling = argument == setup::UNINSTALL;
    let updated = argument == setup::UPDATED;
    let first = if uninstalling {
        State::Uninstall([false; 3], install::installed_sizes())
    } else if updated {
        State::Updates(Screen::new(first_state()))
    } else {
        first_state()
    };
    setup::erase_old();
    // Rien à chercher tant que l'installation n'est pas faite.
    let look_for_updates = matches!(first, State::Idle | State::Updates(_));
    let updates: Arc<Mutex<Check>> = Arc::default();
    let state = Arc::new(Mutex::new(first));
    let stop = Arc::new(AtomicBool::new(false));
    let app = App {
        // Un lien passé en argument pré-remplit le champ.
        url: match (uninstalling, updated) {
            (true, _) => String::new(),
            (_, true) => std::env::args().nth(2).unwrap_or_default(),
            _ => argument,
        },
        updates: updates.clone(),
        state: state.clone(),
        stop: stop.clone(),
        running: running.clone(),
        quality: Quality::FullHd,
        focused: false,
        was_busy: false,
        paste_asked: None,
        reels: Reels::default(),
        pictures: None,
        resizer: Resizer::default(),
    };
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("ConvertMP4")
            .with_inner_size(cassette::SIZE * size::load())
            .with_resizable(false)
            .with_maximize_button(false)
            // Pas de cadre Windows : la fenêtre a la forme de la cassette.
            .with_decorations(false)
            .with_transparent(true)
            .with_icon(cassette::icon()),
        centered: true,
        ..Default::default()
    };
    let result = eframe::run_native(
        "ConvertMP4",
        options,
        Box::new(|cc| {
            style(&cc.egui_ctx);
            no_frame(cc);
            if look_for_updates {
                look_up(&updates, &cc.egui_ctx);
            }
            Ok(Box::new(app))
        }),
    );
    // Fenêtre fermée en plein travail : ne laisse pas yt-dlp ou ffmpeg tourner seuls.
    if let Some(tools) = running.lock().unwrap().take() {
        tools.cancel();
    }
    stop.store(true, Ordering::Relaxed);
    let limit = Instant::now() + Duration::from_secs(3);
    while matches!(*state.lock().unwrap(), State::Busy(Stage::Installing(..) | Stage::Updating(..)))
        && Instant::now() < limit
    {
        std::thread::sleep(Duration::from_millis(50));
    }
    if matches!(*state.lock().unwrap(), State::Removed) {
        setup::erase_later();
    }
    result
}

#[derive(Clone)]
enum State {
    Idle,
    Busy(Stage),
    Done(Ready),
    /// Des outils manquent : on coche ce qu'il faut installer.
    Install(Setup),
    /// Lignes cochées, et place à récupérer pour chacune (Mo).
    Uninstall([bool; 3], [u64; 3]),
    Removed,
    Updates(Screen),
    /// L'échec, et la vidéo sur laquelle on travaillait s'il y en avait une.
    Failed(Failure, Option<Ready>),
}

#[derive(Clone)]
struct Setup {
    plan: install::Plan,
    choice: [bool; 3],
    error: Option<String>,
    /// L'application elle-même est à installer.
    with_app: bool,
    /// La vidéo à retrouver ensuite.
    before: Option<Ready>,
}

impl Setup {
    /// Coche ce qui manque ; ce qui est déjà installé reste décoché.
    fn new(before: Option<Ready>, error: Option<String>) -> Self {
        let with_app = !setup::running_installed();
        let plan = install::Plan::check();
        let choice = plan.sizes.map(|size| size > 0);
        Setup { plan, choice, error, with_app, before }
    }
}

/// L'écran des mises à jour.
#[derive(Clone)]
struct Screen {
    /// Là où « Retour » ramène.
    back: Box<State>,
    /// Lignes décochées : ConvertMP4, puis celles de `install::PARTS`.
    skipped: [bool; 4],
    error: Option<String>,
}

impl Screen {
    fn new(back: State) -> Self {
        Screen { back: Box::new(back), skipped: [false; 4], error: None }
    }
}

/// Recherche des mises à jour.
#[derive(Default)]
enum Check {
    #[default]
    Never,
    Running,
    Done(Result<Updates, String>),
}

impl Check {
    fn found_some(&self) -> bool {
        matches!(self, Check::Done(Ok(found)) if found.available() != [false; 4])
    }
}

/// Cherche les mises à jour hors du fil d'affichage.
fn look_up(updates: &Arc<Mutex<Check>>, ctx: &egui::Context) {
    let mut check = updates.lock().unwrap();
    if matches!(*check, Check::Running) {
        return;
    }
    *check = Check::Running;
    let (updates, ctx) = (updates.clone(), ctx.clone());
    std::thread::spawn(move || {
        let found = Updates::check();
        *updates.lock().unwrap() = Check::Done(found);
        ctx.request_repaint();
    });
}

/// « 276 Mo » ou « 2,4 Go ».
fn size_text(size: u64) -> String {
    match size {
        0..1_000 => format!("{size} Mo"),
        _ => format!("{:.1} Go", size as f64 / 1_000.0).replace('.', ","),
    }
}

/// Vidéo affichée avec ses boutons.
#[derive(Clone)]
struct Ready {
    title: String,
    files: Vec<PathBuf>,
    warning: Option<String>,
    /// Vidéo du PC, pas encore traduite.
    local: bool,
    /// La vidéo d'origine et la langue, si c'est une traduction.
    translated: Option<(PathBuf, Lang)>,
}

impl Ready {
    fn local(file: PathBuf) -> Self {
        Ready {
            title: "Prête à traduire".into(),
            files: vec![file],
            warning: None,
            local: true,
            translated: None,
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Quality {
    Hd,
    FullHd,
    Max,
}

impl Quality {
    const ALL: [Quality; 3] = [Quality::Hd, Quality::FullHd, Quality::Max];

    fn label(self) -> &'static str {
        match self {
            Quality::Hd => "720p",
            Quality::FullHd => "1080p",
            Quality::Max => "4K",
        }
    }

    fn resolution(self) -> u32 {
        match self {
            Quality::Hd => 720,
            Quality::FullHd => 1080,
            Quality::Max => 2160,
        }
    }
}

struct App {
    url: String,
    state: Arc<Mutex<State>>,
    running: Arc<Mutex<Option<Arc<Tools>>>>,
    /// Interrompt l'installation.
    stop: Arc<AtomicBool>,
    updates: Arc<Mutex<Check>>,
    quality: Quality,
    focused: bool,
    was_busy: bool,
    /// Quand « Convertir », cliqué sans lien, a demandé le contenu du presse-papiers.
    paste_asked: Option<Instant>,
    reels: Reels,
    pictures: Option<Pictures>,
    resizer: Resizer,
}

impl eframe::App for App {
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        [0.0; 4]
    }

    fn raw_input_hook(&mut self, ctx: &egui::Context, input: &mut egui::RawInput) {
        self.resizer.fit(ctx, input);
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        egui::CentralPanel::default().frame(Frame::NONE).show(ui, |ui| {
            // Pendant un changement de taille, egui connaît la fenêtre avec une image de retard.
            ui.set_clip_rect(Rect::EVERYTHING);
            self.receive(ui);
            let state = self.state.lock().unwrap().clone();
            let busy = matches!(state, State::Busy(_));
            if self.was_busy && matches!(state, State::Done(_)) {
                // Le champ se vide : prêt pour la vidéo suivante.
                self.url.clear();
            }
            self.was_busy = busy;

            // Sans barre de titre, la cassette se déplace en la prenant n'importe où.
            let shell = Rect::from_min_size(pos2(0.0, 0.0), cassette::SIZE);
            if ui.interact(shell, egui::Id::unique("coque"), Sense::drag()).drag_started() {
                ui.ctx().send_viewport_cmd(egui::ViewportCommand::StartDrag);
            }
            let searching =
                matches!(state, State::Updates(_)) && matches!(*self.updates.lock().unwrap(), Check::Running);
            self.reels.advance(ui.ctx(), tape_moved(&state), busy || searching);
            self.resizer.handle(ui);
            let pictures = self.pictures.get_or_insert_with(|| Pictures::load(ui.ctx()));
            pictures.sharpen(ui.ctx());
            cassette::draw(ui.painter(), pictures, &self.reels);
            cassette::window_buttons(ui);
            if setting_up(&state) {
                cassette::hide_controls(ui.painter(), pictures);
            } else {
                ui.add_enabled_ui(!busy, |ui| {
                    self.show_slot(ui);
                    self.show_quality(ui);
                });
            }
            self.show_gear(ui, &state);
            self.show_state(ui, &state);
        });
    }
}

/// Installation ou désinstallation : ni lien ni qualité à choisir.
fn setting_up(state: &State) -> bool {
    matches!(
        state,
        State::Install(_)
            | State::Uninstall(..)
            | State::Removed
            | State::Updates(_)
            | State::Busy(Stage::Installing(..) | Stage::Updating(..) | Stage::Removing)
    )
}

/// Part de la bande déjà passée à droite ; la traduction compte pour un seul trajet.
fn tape_moved(state: &State) -> f32 {
    let step = |done: f32, p: u32| (done + p as f32 / 100.0) / 3.0;
    match state {
        State::Idle | State::Install(_) | State::Failed(..) => 0.0,
        State::Uninstall(..) | State::Removed | State::Updates(_) => 0.0,
        State::Done(ready) if ready.local => 0.0,
        State::Done(_) => 1.0,
        State::Busy(stage) => match *stage {
            Stage::Removing | Stage::Connecting => 0.0,
            Stage::Installing(_, p) | Stage::Updating(_, p) => p as f32 / 100.0,
            Stage::Downloading(p) | Stage::Converting(p) => p as f32 / 100.0,
            Stage::Transcribing(p) => step(0.0, p),
            Stage::Translating(p) => step(1.0, p),
            Stage::Burning(p) => step(2.0, p),
        },
    }
}

impl App {
    /// Vidéo glissée dans la fenêtre, ou lien collé n'importe où.
    fn receive(&mut self, ui: &mut egui::Ui) {
        let state = self.state.lock().unwrap().clone();
        if matches!(state, State::Busy(_)) || setting_up(&state) {
            return;
        }
        let dropped = ui.input(|i| i.raw.dropped_files.first().map(|f| f.path().to_path_buf()));
        if let Some(file) = dropped.filter(|file| file.is_file()) {
            self.url.clear();
            *self.state.lock().unwrap() = State::Done(Ready::local(file));
        }

        let asked = self.paste_asked.is_some_and(|at| at.elapsed() < Duration::from_secs(1));
        let in_field = ui.memory(|m| m.has_focus(field_id()));
        if in_field && !asked {
            return;
        }
        let pasted = ui.input_mut(|i| {
            let at = i.events.iter().position(|e| matches!(e, Event::Paste(_)))?;
            match i.events.remove(at) {
                Event::Paste(text) => Some(text),
                _ => None,
            }
        });
        if let Some(text) = pasted {
            self.url = text.trim().to_string();
            self.paste_asked = None;
            if asked {
                self.start(ui.ctx());
            }
        }
    }

    /// Sous le volet : le lien et la touche principale.
    fn show_slot(&mut self, ui: &mut egui::Ui) {
        let empty = self.url.trim().is_empty();
        let label = if is_path(&self.url) { "Ouvrir" } else { "Convertir" };
        let (hint, text) = if ui.is_enabled() {
            (Color32::from_rgb(0xA4, 0xA9, 0xAE), Color32::from_rgb(0xF1, 0xF2, 0xF3))
        } else {
            (Color32::from_rgb(0x7D, 0x82, 0x87), Color32::from_rgb(0x7D, 0x82, 0x87))
        };
        ui.visuals_mut().weak_text_color = Some(hint);
        let field = egui::TextEdit::singleline(&mut self.url)
            .id(field_id())
            .frame(Frame::NONE)
            .font(cassette::plain(38.0))
            .text_color(text)
            .hint_text("Lien de la vidéo")
            .align(egui::Align2::LEFT_CENTER);
        let field = ui.put(cassette::FIELD.shrink2(vec2(16.0, 6.0)).translate(vec2(0.0, 1.5)), field);
        if !self.focused {
            field.request_focus();
            self.focused = true;
        }
        if field.has_focus() {
            cassette::field_ring(ui.painter());
        }
        let enter = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        let clicked = cassette::key(ui, cassette::MAIN_KEY, label, Kind::Lit, 37.0);
        if clicked && empty {
            self.paste_asked = Some(Instant::now());
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::RequestPaste);
        } else if !empty && (clicked || enter) {
            self.start(ui.ctx());
        }
    }

    /// En bas de l'étiquette, à la place de « VHS Standard T-120 ».
    fn show_quality(&mut self, ui: &mut egui::Ui) {
        let choices = Quality::ALL.map(|quality| (quality.label(), quality == self.quality));
        if let Some(choice) = cassette::selector(ui, choices) {
            self.quality = Quality::ALL[choice];
        }
    }

    /// Le message écrit sur l'étiquette, et les touches du bas.
    fn show_state(&mut self, ui: &mut egui::Ui, state: &State) {
        match state {
            State::Idle => {
                let note = if ui.input(|i| !i.raw.hovered_files.is_empty()) {
                    Note::new("Lâchez-la ici !", INK).line("La vidéo sera prête à traduire.", 2)
                } else if is_path(&self.url) {
                    Note::new("Tout est prêt", INK).line("Cliquez sur Ouvrir.", 1)
                } else if !self.url.trim().is_empty() {
                    Note::new("Tout est prêt", INK).line("Cliquez sur Convertir.", 1)
                } else {
                    Note::new("Collez un lien", INK).line("YouTube, X, TikTok, Instagram...", 1)
                };
                let last = match self.quality {
                    Quality::Max => "La 4K est plus lente à préparer.",
                    _ => "Ou glissez ici une vidéo du PC\npour la traduire.",
                };
                write_note(ui, note.line(last, 2));
            }
            State::Busy(stage) => self.show_progress(ui, *stage),
            State::Done(ready) => {
                let mut note = Note::new(&ready.title, INK).line(&file_name(ready), 1);
                note = match (&ready.warning, &ready.translated) {
                    (Some(warning), _) => note.line(warning, 2),
                    (None, Some((_, lang))) => {
                        note.line(&format!("Sous-titres en {}", lang.name()), 1)
                    }
                    (None, None) if ready.local => note.line("Choisissez la langue en bas.", 1),
                    (None, None) => note.line(if cfg!(windows) { "Rangée dans Vidéos\\ConvertMP4" } else { "Rangée dans Vidéos/ConvertMP4" }, 1),
                };
                write_note(ui, note);
                self.show_actions(ui, ready);
            }
            State::Install(setup) => self.show_install(ui, setup),
            State::Updates(screen) => self.show_updates(ui, screen),
            State::Uninstall(choice, sizes) => self.show_uninstall(ui, *choice, *sizes),
            State::Removed => {
                let note = Note::new("C'est désinstallé", INK)
                    .line("Vos vidéos sont toujours là,\nrien n'y a été touché.", 2);
                write_note(ui, note);
                if cassette::key(ui, cassette::SINGLE_KEY, "Fermer", Kind::Lit, 34.0) {
                    ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
                }
            }
            State::Failed(failure, before) => {
                let (title, detail) = explain(failure, before.is_some());
                write_note(ui, Note::new(title, RED).line(&detail, 3));
                if let Some(before) = before {
                    self.show_actions(ui, before);
                } else if normalize(&self.url).is_some()
                    && cassette::key(ui, cassette::SINGLE_KEY, "Réessayer", Kind::Lit, 34.0)
                {
                    self.start(ui.ctx());
                }
            }
        }
    }

    /// Annonce ce qui manque, avec sa taille ; rien ne s'installe sans un clic.
    fn show_install(&mut self, ui: &mut egui::Ui, setup: &Setup) {
        let mut setup = setup.clone();
        if let Some(error) = &setup.error {
            write_note(ui, Note::new("Ça n'a pas marché", RED).line(&capitalized(error), 3));
            if cassette::key(ui, cassette::SINGLE_KEY, "Continuer", Kind::Lit, 34.0) {
                *self.state.lock().unwrap() = State::Install(Setup::new(setup.before, None));
            }
            return;
        }
        let total = setup.plan.total(setup.choice);
        let lacking = setup.plan.lacking(setup.choice);
        let title = if lacking > 0 {
            Note::new(&format!("Disque : il manque {}", size_text(lacking)), RED)
        } else if total == 0 {
            let nothing = if setup.with_app { "Installer ConvertMP4 ?" } else { "Rien à installer" };
            Note::new(nothing, INK)
        } else {
            Note::new(&format!("À installer : {}", size_text(total)), INK)
        };
        write_note(ui, title);
        for (i, name) in install::PARTS.iter().enumerate() {
            let size = setup.plan.sizes[i];
            let (text, checked) = match size {
                0 => (format!("{name} : déjà installé"), None),
                _ => (format!("{name} : {}", size_text(size)), Some(setup.choice[i])),
            };
            if cassette::check_box(ui, i, &text, checked) {
                setup.choice[i] = !setup.choice[i];
                *self.state.lock().unwrap() = State::Install(setup.clone());
            }
        }
        let ready = (total > 0 || setup.with_app) && lacking == 0;
        let go = ui.add_enabled_ui(ready, |ui| {
            cassette::key(ui, cassette::middle_key(0), "Installer", Kind::Lit, 34.0)
        });
        if go.inner {
            self.install(ui.ctx(), &setup);
        }
        let skip = if setup.with_app { "Sans installer" } else { "Plus tard" };
        if cassette::key(ui, cassette::middle_key(1), skip, Kind::Plain, 34.0) {
            install::remember_offer();
            *self.state.lock().unwrap() = setup.before.map_or(State::Idle, State::Done);
        }
        if cassette::key(ui, cassette::middle_key(2), "En savoir plus", Kind::Plain, 34.0) {
            browse("https://github.com/karimbel/ConvertMP4#installation");
        }
    }

    /// Installe ce qui est coché, puis revient à la vidéo ou au lien en attente.
    fn install(&self, ctx: &egui::Context, setup: &Setup) {
        *self.state.lock().unwrap() = State::Busy(Stage::Installing("", 0));
        self.stop.store(false, Ordering::Relaxed);
        let (state, stop, ctx) = (self.state.clone(), self.stop.clone(), ctx.clone());
        let (choice, before, with_app) = (setup.choice, setup.before.clone(), setup.with_app);
        let waiting = match before.as_ref().and_then(|ready| ready.files.first()) {
            Some(file) => file.display().to_string(),
            None => self.url.trim().to_string(),
        };
        std::thread::spawn(move || {
            let set = |new: State| {
                *state.lock().unwrap() = new;
                ctx.request_repaint();
            };
            let result = install::install(choice, false, &stop, &|what, percent| {
                set(State::Busy(Stage::Installing(what, percent)));
            });
            let result = result.and_then(|()| if with_app { setup::install_app() } else { Ok(()) });
            set(match result {
                Ok(()) => {
                    install::remember_offer();
                    if with_app {
                        // La version installée prend le relais.
                        setup::open_installed(&waiting);
                        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    }
                    before.map_or(State::Idle, State::Done)
                }
                Err(error) => {
                    let error = Some(error).filter(|error| error != install::CANCELLED);
                    State::Install(Setup::new(before, error))
                }
            });
        });
    }

    /// La roue : ouvre les mises à jour, ou les referme. Rien pendant un travail ou l'installation.
    fn show_gear(&self, ui: &mut egui::Ui, state: &State) {
        let active = matches!(state, State::Updates(_) | State::Busy(Stage::Updating(..)));
        if !active && (matches!(state, State::Busy(_)) || setting_up(state)) {
            return;
        }
        let news = !active && self.updates.lock().unwrap().found_some();
        if !cassette::gear(ui, active, news) {
            return;
        }
        match state {
            State::Updates(screen) => *self.state.lock().unwrap() = (*screen.back).clone(),
            State::Busy(_) => {}
            _ => {
                *self.state.lock().unwrap() = State::Updates(Screen::new(state.clone()));
                // Ce qui a été trouvé à l'ouverture suffit ; sinon, regarde de nouveau.
                if !news {
                    look_up(&self.updates, ui.ctx());
                }
            }
        }
    }

    /// Les mêmes cases qu'à l'installation, avec l'application en plus.
    fn show_updates(&mut self, ui: &mut egui::Ui, screen: &Screen) {
        let set = |new: State| *self.state.lock().unwrap() = new;
        let found = match &*self.updates.lock().unwrap() {
            Check::Done(found) => Some(found.clone()),
            _ => None,
        };
        let error = screen.error.clone().or(found.as_ref().and_then(|found| found.as_ref().err().cloned()));
        if let Some(error) = error {
            write_note(ui, Note::new("Ça n'a pas marché", RED).line(&capitalized(&error), 3));
            if cassette::key(ui, two_keys(0), "Réessayer", Kind::Lit, 34.0) {
                set(State::Updates(Screen { error: None, ..screen.clone() }));
                look_up(&self.updates, ui.ctx());
            }
            if cassette::key(ui, two_keys(1), "Retour", Kind::Plain, 34.0) {
                set((*screen.back).clone());
            }
            return;
        }
        let Some(Ok(found)) = found else {
            write_note(ui, Note::new("Un instant...", INK).line("Recherche des mises à jour", 1));
            if cassette::key(ui, cassette::SINGLE_KEY, "Retour", Kind::Plain, 34.0) {
                set((*screen.back).clone());
            }
            return;
        };

        let available = found.available();
        let choice: [bool; 4] = std::array::from_fn(|i| available[i] && !screen.skipped[i]);
        let total = found.total(choice);
        let lacking = found.plan.lacking([choice[1], choice[2], choice[3]]);
        write_note(ui, if lacking > 0 {
            Note::new(&format!("Disque : il manque {}", size_text(lacking)), RED)
        } else if available == [false; 4] {
            Note::new("Tout est à jour", INK)
        } else if total == 0 {
            Note::new("Rien de coché", INK)
        } else {
            Note::new(&format!("Mises à jour : {}", size_text(total)), INK)
        });
        for i in 0..4 {
            let name = if i == 0 { "ConvertMP4" } else { install::PARTS[i - 1] };
            let news = match (i, &found.app) {
                (0, Some(version)) => format!("version {version}"),
                (0, None) => "à jour".into(),
                _ if available[i] => size_text(found.plan.sizes[i - 1]),
                _ => match found.status[i - 1] {
                    Status::Current => "à jour",
                    Status::Absent => "non installé",
                    Status::Apart => "géré à part",
                }
                .into(),
            };
            let checked = available[i].then_some(choice[i]);
            if cassette::check_box(ui, i, &format!("{name} : {news}"), checked) {
                let mut screen = screen.clone();
                screen.skipped[i] = !screen.skipped[i];
                set(State::Updates(screen));
            }
        }

        if available == [false; 4] {
            if cassette::key(ui, cassette::SINGLE_KEY, "Retour", Kind::Lit, 34.0) {
                set((*screen.back).clone());
            }
            return;
        }
        let go = ui.add_enabled_ui(total > 0 && lacking == 0, |ui| {
            cassette::key(ui, two_keys(0), "Mettre à jour", Kind::Lit, 34.0)
        });
        if cassette::key(ui, two_keys(1), "Retour", Kind::Plain, 34.0) {
            set((*screen.back).clone());
        }
        if go.inner {
            self.update(ui.ctx(), found, choice, screen);
        }
    }

    /// Met à jour ce qui est coché, puis montre où on en est ; relance l'application si elle a changé.
    fn update(&self, ctx: &egui::Context, found: Updates, choice: [bool; 4], screen: &Screen) {
        *self.state.lock().unwrap() = State::Busy(Stage::Updating("", 0));
        self.stop.store(false, Ordering::Relaxed);
        let (state, stop, ctx) = (self.state.clone(), self.stop.clone(), ctx.clone());
        let (updates, screen) = (self.updates.clone(), screen.clone());
        let waiting = match &*screen.back {
            State::Done(ready) => ready.files.first().map(|file| file.display().to_string()),
            _ => None,
        };
        let waiting = waiting.unwrap_or_else(|| self.url.trim().to_string());
        std::thread::spawn(move || {
            let set = |new: State| {
                *state.lock().unwrap() = new;
                ctx.request_repaint();
            };
            let result = found.apply(choice, &stop, &|what, percent| {
                set(State::Busy(Stage::Updating(what, percent)));
            });
            if let Ok(Some(exe)) = &result {
                // La nouvelle version prend le relais, sur ce même écran.
                setup::open(exe, &[setup::UPDATED, &waiting]);
                set(*screen.back);
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                return;
            }
            // Même interrompu, un outil a pu être remplacé.
            look_up(&updates, &ctx);
            let error = result.err().filter(|error| error != install::CANCELLED);
            set(State::Updates(Screen { error, ..screen }));
        });
    }

    /// Demande quels outils partent avec l'application ; rien n'est coché d'avance.
    fn show_uninstall(&mut self, ui: &mut egui::Ui, mut choice: [bool; 3], sizes: [u64; 3]) {
        write_note(ui, Note::new("Enlever aussi :", INK));
        for (i, name) in install::PARTS.iter().enumerate() {
            let (text, checked) = match sizes[i] {
                0 => (format!("{name} : rien"), None),
                size => (format!("{name} : {}", size_text(size)), Some(choice[i])),
            };
            if cassette::check_box(ui, i, &text, checked) {
                choice[i] = !choice[i];
                *self.state.lock().unwrap() = State::Uninstall(choice, sizes);
            }
        }
        if cassette::key(ui, cassette::bottom_key(1), "Désinstaller", Kind::Lit, 34.0) {
            *self.state.lock().unwrap() = State::Busy(Stage::Removing);
            let (state, ctx) = (self.state.clone(), ui.ctx().clone());
            std::thread::spawn(move || {
                *state.lock().unwrap() = match setup::uninstall(choice) {
                    Ok(()) => State::Removed,
                    Err(error) => State::Failed(Failure::Other(error), None),
                };
                ctx.request_repaint();
            });
        }
        if cassette::key(ui, cassette::bottom_key(2), "Annuler", Kind::Plain, 34.0) {
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }

    fn start(&mut self, ctx: &egui::Context) {
        if let Some(file) = local_file(&self.url) {
            self.url.clear();
            *self.state.lock().unwrap() = State::Done(Ready::local(file));
            return;
        }
        let url = match normalize(&self.url) {
            Some(url) => url,
            None => {
                let failure = Failure::Other("ce texte n'est pas un lien de vidéo".into());
                *self.state.lock().unwrap() = State::Failed(failure, None);
                return;
            }
        };
        self.url = url.clone();
        let quality = self.quality;
        self.run(ctx, Stage::Connecting, None, move |tools, status| {
            let options = Options {
                inputs: Vec::new(),
                output: None,
                jobs: 1,
                resolution: Some(quality.resolution()),
                best: quality == Quality::Max,
                playlist: false,
                cookies: None,
                translate: None,
            };
            let result = convert_link(&url, &default_output_dir(), 0, &options, tools, status)?;
            Ok(Ready {
                title: match result.files.len() {
                    1 => "C'est prêt !".to_string(),
                    n => format!("{n} vidéos prêtes !"),
                },
                files: result.files,
                warning: result.warning,
                local: false,
                translated: None,
            })
        });
    }

    /// Traduit `source` ; après une correction des sous-titres, refait seulement l'incrustation.
    fn translate(&self, ctx: &egui::Context, source: PathBuf, lang: Lang, before: Ready) {
        self.run(ctx, Stage::Transcribing(0), Some(before), move |tools, status| {
            let dir = source.parent().unwrap_or(Path::new(""));
            let file = translate(&source, dir, lang, tools, status)?;
            Ok(Ready {
                title: "Et voilà !".to_string(),
                files: vec![file],
                warning: None,
                local: false,
                translated: Some((source, lang)),
            })
        });
    }

    /// Travaille hors du fil d'affichage. `before` : ce qui revient à l'écran si on annule.
    fn run(
        &self,
        ctx: &egui::Context,
        first: Stage,
        before: Option<Ready>,
        work: impl FnOnce(&Tools, &dyn Fn(Stage)) -> Result<Ready, Failure> + Send + 'static,
    ) {
        *self.state.lock().unwrap() = State::Busy(first);
        let needs_download = matches!(first, Stage::Connecting);
        let (state, running, ctx) = (self.state.clone(), self.running.clone(), ctx.clone());
        std::thread::spawn(move || {
            let set = |new: State| {
                *state.lock().unwrap() = new;
                ctx.request_repaint();
            };
            let result = Tools::find(needs_download, true)
                .map_err(Failure::MissingTools)
                .and_then(|tools| {
                    let tools = Arc::new(tools);
                    *running.lock().unwrap() = Some(tools.clone());
                    work(&tools, &|stage| set(State::Busy(stage)))
                });
            *running.lock().unwrap() = None;
            set(match (result, before) {
                (Ok(ready), _) => State::Done(ready),
                (Err(Failure::Cancelled), Some(before)) => State::Done(before),
                (Err(Failure::Cancelled), None) => State::Idle,
                (Err(Failure::MissingTools(_)), before) => State::Install(Setup::new(before, None)),
                (Err(failure), before) => State::Failed(failure, before),
            });
        });
    }

    fn show_progress(&self, ui: &mut egui::Ui, stage: Stage) {
        let installing;
        let (percent, line) = match stage {
            Stage::Installing(what, p) => {
                installing = format!("Installation : {what}\nLaissez la fenêtre ouverte.");
                (Some(p), installing.as_str())
            }
            Stage::Updating(what, p) => {
                installing = format!("Mise à jour : {what}\nLaissez la fenêtre ouverte.");
                (Some(p), installing.as_str())
            }
            Stage::Removing => (None, "Désinstallation"),
            Stage::Connecting => (None, "Recherche de la vidéo"),
            Stage::Downloading(p) => (Some(p), "Téléchargement"),
            Stage::Converting(p) => (Some(p), "Conversion en MP4"),
            Stage::Transcribing(p) => (Some(p), "Étape 1 sur 3 : écoute de la vidéo"),
            Stage::Translating(0) => (None, "Étape 2 sur 3 : préparation,\nenviron 1 minute"),
            Stage::Translating(p) => (Some(p), "Étape 2 sur 3 : traduction"),
            Stage::Burning(p) => (Some(p), "Étape 3 sur 3 : ajout des sous-titres"),
        };
        let mut note = match percent {
            Some(p) => Note::new(&format!("{p} %"), INK),
            None => Note::new("Un instant...", INK),
        };
        if percent.is_some() {
            note.title_size = 70.0;
        }
        write_note(ui, note.line(line, 2));
        if stage == Stage::Removing
            || !cassette::key(ui, cassette::SINGLE_KEY, "Annuler", Kind::Plain, 34.0) {
            return;
        }
        self.stop.store(true, Ordering::Relaxed);
        if let Some(tools) = self.running.lock().unwrap().clone()
        {
            // taskkill prend un instant : hors du fil d'affichage.
            std::thread::spawn(move || tools.cancel());
        }
    }

    /// Quatre touches, l'action la plus probable en rose.
    fn show_actions(&self, ui: &mut egui::Ui, ready: &Ready) {
        let Some(file) = ready.files.first() else {
            return;
        };
        let mut key = |place: usize, text: &str| {
            let kind = if place == 0 { Kind::Lit } else { Kind::Plain };
            cassette::key(ui, cassette::bottom_key(place), text, kind, 34.0)
        };
        if key(0, "Lire la vidéo") {
            open(file);
        }
        if key(1, "Ouvrir le dossier") {
            show_in_folder(file);
        }
        let wanted = match &ready.translated {
            None => {
                let french = key(2, "Traduire en français").then_some(Lang::French);
                let english = key(3, "Traduire en anglais").then_some(Lang::English);
                french.or(english).map(|lang| (file.clone(), lang))
            }
            Some((source, lang)) => {
                if key(2, "Corriger le texte") {
                    edit(&subtitles_of(file));
                }
                key(3, "Refaire la vidéo").then(|| (source.clone(), *lang))
            }
        };
        if let Some((source, lang)) = wanted {
            self.translate(ui.ctx(), source, lang, ready.clone());
        }
    }
}

/// Deux touches au milieu, comme à la désinstallation.
fn two_keys(place: usize) -> Rect {
    cassette::bottom_key(place + 1)
}

fn field_id() -> egui::Id {
    egui::Id::unique("lien")
}

fn file_name(ready: &Ready) -> String {
    let name = ready.files.first().and_then(|f| f.file_name());
    name.unwrap_or_default().to_string_lossy().into_owned()
}

fn explain(failure: &Failure, translating: bool) -> (&'static str, String) {
    match failure {
        Failure::NeedsLogin(_) => (
            "Accès refusé",
            "Le site refuse cette vidéo : elle est peut-être privée, ou réservée aux personnes \
             connectées."
                .to_string(),
        ),
        other if translating => ("Pas de traduction", capitalized(&other.to_string())),
        other => ("Ça n'a pas marché", capitalized(&other.to_string())),
    }
}

fn capitalized(text: &str) -> String {
    let mut chars = text.chars();
    chars.next().map_or(String::new(), |c| c.to_uppercase().chain(chars).collect())
}

/// Ce qui est écrit sur l'étiquette.
struct Note {
    title: String,
    /// Taille du titre, dans les cotes de la photo modèle.
    title_size: f32,
    color: Color32,
    /// Texte et nombre de lignes au plus.
    lines: Vec<(String, usize)>,
}

impl Note {
    fn new(title: &str, color: Color32) -> Self {
        Note {
            title: title.to_string(),
            title_size: 50.0,
            color,
            lines: Vec::new(),
        }
    }

    fn line(mut self, text: &str, rows: usize) -> Self {
        self.lines.push((text.to_string(), rows));
        self
    }
}

/// Écrit sur les lignes imprimées de l'étiquette : le titre à la main, puis trois lignes au plus.
fn write_note(ui: &mut egui::Ui, note: Note) {
    let painter = ui.painter();
    let (left, width) = (cassette::LABEL_LEFT, cassette::LABEL_WIDTH);
    let title = |size| {
        let font = FontId::new(cassette::length(size), FontFamily::Name("main".into()));
        painter.layout_no_wrap(note.title.clone(), font, note.color)
    };
    let mut galley = title(note.title_size);
    if galley.size().x > width {
        galley = title(note.title_size * width / galley.size().x * 0.98);
    }
    cassette::write(painter, left, cassette::TITLE_LINE, galley, note.color);

    let color = Color32::from_rgb(0x22, 0x26, 0x2C);
    let lines = cassette::TEXT_LINES;
    let mut next = 0;
    let mut elided = false;
    for (text, rows) in &note.lines {
        let free = lines.len() - next;
        if free == 0 {
            elided = true;
            break;
        }
        let mut format = TextFormat::simple(cassette::plain(33.0), color);
        format.line_height = Some(lines[1] - lines[0]);
        let mut job = LayoutJob::single_section(text.clone(), format);
        job.wrap = TextWrapping {
            max_width: width,
            max_rows: free.min(*rows),
            break_anywhere: *rows == 1,
            ..Default::default()
        };
        let galley = painter.layout_job(job);
        elided |= galley.elided;
        let used = galley.rows.len();
        cassette::write(painter, left, lines[next], galley, color);
        next += used;
    }
    if elided {
        let area = Rect::from_min_max(
            pos2(left, cassette::TITLE_LINE),
            pos2(left + width, lines[2] + 5.0),
        );
        let full: Vec<&str> = note.lines.iter().map(|(text, _)| text.as_str()).collect();
        ui.interact(area, egui::Id::unique("note"), Sense::hover()).on_hover_text(full.join("\n"));
    }
}

#[cfg(windows)]
fn explorer(raw: &str) {
    use std::os::windows::process::CommandExt;
    let _ = Command::new("explorer.exe").raw_arg(raw).spawn();
}

#[cfg(windows)]
fn open(file: &Path) {
    explorer(&format!("\"{}\"", file.display()));
}

#[cfg(windows)]
fn show_in_folder(file: &Path) {
    explorer(&format!("/select,\"{}\"", file.display()));
}

#[cfg(windows)]
fn edit(file: &Path) {
    let _ = Command::new("notepad.exe").arg(file).spawn();
}

#[cfg(not(windows))]
fn open(file: &Path) {
    let _ = Command::new("xdg-open").arg(file).spawn();
}

#[cfg(not(windows))]
fn show_in_folder(file: &Path) {
    open(file.parent().unwrap_or(file));
}

#[cfg(not(windows))]
fn edit(file: &Path) {
    open(file);
}

/// Ouvre une page dans le navigateur.
fn browse(url: &str) {
    let program = if cfg!(windows) { "explorer.exe" } else { "xdg-open" };
    let _ = Command::new(program).arg(url).spawn();
}

/// Le champ contient un fichier du PC plutôt qu'un lien.
fn is_path(text: &str) -> bool {
    text.contains('\\') || text.trim_start().starts_with('/')
}

/// Chemin d'une vidéo du PC, collé ou reçu en argument.
fn local_file(raw: &str) -> Option<PathBuf> {
    let path = PathBuf::from(raw.trim().trim_matches('"'));
    (path.is_absolute() && path.is_file()).then_some(path)
}

/// Accepte aussi un lien collé sans « https:// ».
fn normalize(raw: &str) -> Option<String> {
    let raw = raw.trim().trim_matches('"');
    if raw.is_empty() || raw.contains(char::is_whitespace) {
        return None;
    }
    if is_url(raw) {
        return Some(raw.to_string());
    }
    let host = raw.split('/').next().unwrap_or_default();
    (host.contains('.') && !raw.contains(['\\', ':'])).then(|| format!("https://{raw}"))
}

fn bold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("gras".into()))
}

/// Windows 11 entoure même une fenêtre transparente d'un filet arrondi et d'une ombre : seule la
/// cassette doit se voir.
#[cfg(windows)]
fn no_frame(cc: &eframe::CreationContext) {
    use winit::platform::windows::{CornerPreference, WindowExtWindows};
    if let Some(window) = cc.winit_window() {
        window.set_undecorated_shadow(false);
        window.set_border_color(None);
        window.set_corner_preference(CornerPreference::DoNotRound);
    }
}

#[cfg(not(windows))]
fn no_frame(_: &eframe::CreationContext) {}

fn style(ctx: &egui::Context) {
    ctx.set_fonts(fonts());
    // Le thème reste celui de Windows (barre de titre) ; seul l'intérieur a ses propres couleurs.
    ctx.all_styles_mut(|style| {
        for text_style in [TextStyle::Body, TextStyle::Button] {
            style.text_styles.insert(text_style, FontId::proportional(16.0));
        }
        style.visuals = egui::Visuals::light();
        let visuals = &mut style.visuals;
        visuals.override_text_color = None;
        visuals.widgets.noninteractive.fg_stroke.color = INK;
        // Les touches indisponibles ont leurs propres couleurs : pas de voile en plus.
        visuals.disabled_alpha = 1.0;
        visuals.selection.bg_fill = Color32::from_rgb(0x8A, 0x20, 0x49);
        visuals.selection.stroke = Stroke::new(1.0, Color32::WHITE);
        visuals.widgets.inactive.fg_stroke.color = INK;
        style.spacing.button_padding = vec2(8.0, 6.0);
        style.spacing.item_spacing = vec2(8.0, 6.0);
    });
}

/// Bahnschrift, et Segoe Print pour l'écriture à la main : fournies avec Windows.
/// À défaut, la police d'egui.
fn fonts() -> FontDefinitions {
    let mut fonts = FontDefinitions::default();
    let windows = std::env::var_os("WINDIR").unwrap_or_else(|| "C:\\Windows".into());
    let dir = Path::new(&windows).join("Fonts");
    let fallback = fonts.families[&FontFamily::Proportional].clone();
    for (name, file, weight) in [
        ("normal", "bahnschrift.ttf", Some(400.0)),
        ("gras", "bahnschrift.ttf", Some(600.0)),
        ("main", "segoeprb.ttf", None),
    ] {
        let mut family = fallback.clone();
        if let Ok(bytes) = std::fs::read(dir.join(file)) {
            let tweak = FontTweak {
                coords: VariationCoords::new(weight.map(|w| (b"wght", w))),
                ..Default::default()
            };
            let data = FontData::from_owned(bytes).tweak(tweak);
            fonts.font_data.insert(name.into(), Arc::new(data));
            family.insert(0, name.into());
        }
        let key = match name {
            "normal" => FontFamily::Proportional,
            _ => FontFamily::Name(name.into()),
        };
        fonts.families.insert(key, family);
    }
    fonts
}

#[cfg(test)]
mod tests {
    use super::{local_file, normalize, size_text};

    #[test]
    fn sizes_are_readable() {
        assert_eq!(size_text(276), "276 Mo");
        assert_eq!(size_text(23_180), "23,2 Go");
    }

    #[test]
    fn links_are_normalized() {
        assert_eq!(normalize("  https://x.com/a/1 \n").unwrap(), "https://x.com/a/1");
        assert_eq!(normalize("x.com/a/status/1").unwrap(), "https://x.com/a/status/1");
        assert_eq!(normalize("bonjour"), None);
        assert_eq!(normalize("ma vidéo.mp4"), None);
        assert_eq!(normalize("C:\\a.mp4"), None);
        assert_eq!(normalize(""), None);
    }

    #[test]
    fn local_files_are_recognized() {
        let exe = std::env::current_exe().unwrap();
        assert_eq!(local_file(&format!(" \"{}\" ", exe.display())), Some(exe));
        assert_eq!(local_file("https://x.com/a/1"), None);
        assert_eq!(local_file("C:\\absent.mp4"), None);
    }
}
