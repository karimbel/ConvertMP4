//! Taille de la fenêtre : la cassette grandit d'un bloc, sans jamais se déformer.
//!
//! Tout est dessiné dans les cotes de `cassette::SIZE` ; c'est le zoom d'egui qui les amène à
//! la taille réelle de la fenêtre. Textes et traits restent donc nets.

use std::path::PathBuf;

use eframe::egui::gui_zoom::kb_shortcuts;
use eframe::egui::{self, CursorIcon, Event, Rect, Sense, Vec2, ViewportCommand, pos2};

use crate::cassette::SIZE;

const SMALLEST: f32 = 1.0;
const LARGEST: f32 = 6.0;

#[derive(Default)]
pub struct Resizer {
    /// Position de la souris en pixels, indépendante du zoom.
    pointer: Vec2,
    /// Écart entre la souris et le coin de la fenêtre au moment de la prise.
    grip: Option<Vec2>,
}

impl Resizer {
    /// Avant chaque image : cale le zoom sur la taille réelle de la fenêtre.
    pub fn fit(&mut self, ctx: &egui::Context, input: &mut egui::RawInput) {
        ctx.options_mut(|options| options.zoom_with_keyboard = false);
        let native = input.viewport().native_pixels_per_point.unwrap_or(1.0);
        let old = ctx.zoom_factor();
        let new = match input.screen_rect {
            Some(rect) if rect.is_positive() => old * (rect.size() / SIZE).min_elem(),
            _ => old,
        };
        for event in &mut input.events {
            if let Event::PointerMoved(at) | Event::PointerButton { pos: at, .. } = event {
                self.pointer = at.to_vec2() * old * native;
                // egui ne convertit pas les positions quand le zoom change.
                *at = (at.to_vec2() * old / new).to_pos2();
            }
        }
        if (new - old).abs() > 0.0005 {
            ctx.set_zoom_factor(new);
        }
    }

    /// Bord droit, bord bas et coin entre les deux ; ou Ctrl + et Ctrl -.
    pub fn handle(&mut self, ui: &mut egui::Ui) {
        let (w, h) = (SIZE.x, SIZE.y);
        let grips = [
            (Rect::from_min_max(pos2(w - 6.0, 90.0), pos2(w, h)), CursorIcon::ResizeHorizontal),
            (Rect::from_min_max(pos2(0.0, h - 6.0), pos2(w, h)), CursorIcon::ResizeVertical),
            (Rect::from_min_max(pos2(w - 20.0, h - 20.0), pos2(w, h)), CursorIcon::ResizeNwSe),
        ];
        let ctx = ui.ctx().clone();
        let current = SIZE * ctx.pixels_per_point();
        for (rect, cursor) in grips {
            let response = ui
                .interact(rect, egui::Id::unique(("taille", cursor as u8)), Sense::drag())
                .on_hover_and_drag_cursor(cursor);
            if response.drag_started() {
                self.grip = Some(current - self.pointer);
            }
            if let Some(grip) = self.grip.filter(|_| response.dragged()) {
                let ratio = (self.pointer + grip) / SIZE;
                resize(&ctx, match cursor {
                    CursorIcon::ResizeHorizontal => ratio.x,
                    CursorIcon::ResizeVertical => ratio.y,
                    _ => ratio.max_elem(),
                });
            }
            if response.drag_stopped() {
                self.grip = None;
                save(ctx.zoom_factor());
            }
        }

        let pressed = |shortcut| ctx.input_mut(|i| i.consume_shortcut(shortcut));
        let wanted = if pressed(&kb_shortcuts::ZOOM_IN) || pressed(&kb_shortcuts::ZOOM_IN_SECONDARY)
        {
            ctx.zoom_factor() + 0.25
        } else if pressed(&kb_shortcuts::ZOOM_OUT) {
            ctx.zoom_factor() - 0.25
        } else {
            return;
        };
        let native = ctx.native_pixels_per_point().unwrap_or(1.0);
        save(resize(&ctx, wanted * native) / native);
    }
}

/// Demande une fenêtre de `scale` pixels par cote, sans dépasser l'écran ; rend l'échelle retenue.
fn resize(ctx: &egui::Context, scale: f32) -> f32 {
    let now = ctx.pixels_per_point();
    let native = ctx.native_pixels_per_point().unwrap_or(1.0);
    let screen = ctx.input(|i| i.viewport().monitor_size);
    let room = screen.map_or(f32::INFINITY, |screen| (screen * now / SIZE).min_elem());
    let scale = scale.min(room).clamp(SMALLEST * native, LARGEST * native);
    ctx.send_viewport_cmd(ViewportCommand::InnerSize(SIZE * scale / now));
    scale
}

fn memo() -> Option<PathBuf> {
    let local = if cfg!(windows) {
        PathBuf::from(std::env::var_os("LOCALAPPDATA")?)
    } else {
        PathBuf::from(std::env::var_os("HOME")?).join(".local").join("share")
    };
    Some(local.join("ConvertMP4").join("taille.txt"))
}

/// Taille choisie la dernière fois (1 : celle d'origine).
pub fn load() -> f32 {
    let text = memo().and_then(|file| std::fs::read_to_string(file).ok());
    parse(&text.unwrap_or_default())
}

fn parse(text: &str) -> f32 {
    let scale = text.trim().parse().ok().filter(|scale: &f32| scale.is_finite());
    scale.unwrap_or(1.0).clamp(SMALLEST, LARGEST)
}

/// Sans gravité si l'écriture échoue : la cassette reprendra sa taille d'origine.
fn save(scale: f32) {
    if let Some(file) = memo() {
        let _ = std::fs::create_dir_all(file.parent().unwrap_or(&file));
        let _ = std::fs::write(file, format!("{scale:.3}"));
    }
}

#[cfg(test)]
mod tests {
    use super::parse;

    #[test]
    fn remembered_size_is_always_usable() {
        assert_eq!(parse("1.75\n"), 1.75);
        assert_eq!(parse(""), 1.0);
        assert_eq!(parse("NaN"), 1.0);
        assert_eq!(parse("0.2"), 1.0);
        assert_eq!(parse("99"), 6.0);
    }
}
