//! La cassette VHS. La coque et la bobine sont des dessins (dossier « assets ») ; la bande,
//! la rotation, les textes et les touches sont tracés ici.

use std::f32::consts::TAU;
use std::sync::Arc;
use std::time::Duration;

use eframe::egui::epaint::{PathShape, PathStroke};
use eframe::egui::{
    self, Color32, ColorImage, CornerRadius, FontId, Galley, Mesh, Painter, Pos2, Rect, Response,
    Sense, Shape, Stroke, StrokeKind, TextureFilter, TextureHandle, TextureOptions, Vec2, pos2,
    vec2,
};

use crate::bold;

/// Proportions de la cassette modèle.
pub const SIZE: Vec2 = vec2(640.0, 350.0);
pub const PINK: Color32 = Color32::from_rgb(0xFF, 0x86, 0xB1);
pub const INK: Color32 = Color32::from_rgb(0x1C, 0x2A, 0x4A);
pub const RED: Color32 = Color32::from_rgb(0xC4, 0x26, 0x1C);
const WELL: Color32 = Color32::from_rgb(0x0B, 0x0C, 0x0E);

/// Les cotes sont celles relevées sur la photo modèle ; ces fonctions les passent à l'écran.
pub const fn x(photo: f32) -> f32 {
    (photo - 14.0) * SIZE.x / 1578.0
}
pub const fn y(photo: f32) -> f32 {
    (photo - 24.0) * SIZE.y / 864.0
}
pub const fn length(photo: f32) -> f32 {
    photo * SIZE.x / 1578.0
}
pub const fn area(left: f32, top: f32, width: f32, height: f32) -> Rect {
    Rect {
        min: pos2(x(left), y(top)),
        max: pos2(x(left + width), y(top + height)),
    }
}

pub const FIELD: Rect = area(71.0, 145.0, 1022.0, 96.0);
pub const MAIN_KEY: Rect = area(1122.0, 146.0, 414.0, 94.0);
pub const LABEL_LEFT: f32 = x(540.0);
pub const LABEL_WIDTH: f32 = length(530.0);
/// Lignes imprimées de l'étiquette : celle du titre, puis celles du texte.
pub const TITLE_LINE: f32 = y(425.0);
pub const TEXT_LINES: [f32; 3] = [y(472.0), y(520.0), y(568.0)];
/// Cases à cocher : une ligne de plus que le texte, là où se trouve sinon le choix de la qualité.
const BOX_LINES: [f32; 4] = [TEXT_LINES[0], TEXT_LINES[1], TEXT_LINES[2], y(616.0)];
const SELECTOR: Rect = area(644.0, 603.0, 430.0, 58.0);
const LEFT_REEL: Pos2 = pos2(x(412.0), y(488.0));
const RIGHT_REEL: Pos2 = pos2(x(1187.0), y(488.0));
const LEFT_GLASS: Rect = area(58.0, 286.0, 358.0, 402.0);
const RIGHT_GLASS: Rect = area(1183.0, 286.0, 358.0, 406.0);

/// Une des quatre touches du bas.
pub fn bottom_key(place: usize) -> Rect {
    let step = 348.0 + (1466.0 - 4.0 * 348.0) / 3.0;
    area(70.0 + place as f32 * step, 741.0, 348.0, 90.0)
}

/// Trois touches au milieu, pour l'installation.
pub fn middle_key(place: usize) -> Rect {
    let step = bottom_key(1).left() - bottom_key(0).left();
    bottom_key(place).translate(vec2(step / 2.0, 0.0))
}

/// La touche seule, au milieu en bas.
pub const SINGLE_KEY: Rect = area(630.0, 741.0, 348.0, 90.0);

/// La coque existe en plusieurs tailles, pour des stries nettes quelle que soit la fenêtre.
const SHELLS: [(f32, &[u8]); 5] = [
    (1.0, include_bytes!("../../../assets/coque-100.png")),
    (1.5, include_bytes!("../../../assets/coque-150.png")),
    (2.0, include_bytes!("../../../assets/coque-200.png")),
    (3.0, include_bytes!("../../../assets/coque-300.png")),
    (4.0, include_bytes!("../../../assets/coque-400.png")),
];

pub struct Pictures {
    shell: TextureHandle,
    /// Rang de la coque chargée dans `SHELLS`.
    loaded: usize,
    reel: TextureHandle,
}

impl Pictures {
    pub fn load(ctx: &egui::Context) -> Self {
        let loaded = best_shell(ctx);
        Pictures {
            shell: texture(ctx, "coque", SHELLS[loaded].1),
            loaded,
            reel: texture(ctx, "bobine", include_bytes!("../../../assets/bobine.png")),
        }
    }

    /// Change de coque si la fenêtre a changé de taille.
    pub fn sharpen(&mut self, ctx: &egui::Context) {
        let best = best_shell(ctx);
        if best != self.loaded {
            self.shell = texture(ctx, "coque", SHELLS[best].1);
            self.loaded = best;
        }
    }
}

fn best_shell(ctx: &egui::Context) -> usize {
    let wanted = ctx.pixels_per_point() * 0.98;
    let large_enough = SHELLS.iter().position(|(scale, _)| *scale >= wanted);
    large_enough.unwrap_or(SHELLS.len() - 1)
}

fn texture(ctx: &egui::Context, name: &str, png: &[u8]) -> TextureHandle {
    let picture = eframe::icon_data::from_png_bytes(png).expect("image intégrée valide");
    let size = [picture.width as usize, picture.height as usize];
    let options = TextureOptions {
        mipmap_mode: Some(TextureFilter::Linear),
        ..TextureOptions::LINEAR
    };
    ctx.load_texture(name, ColorImage::from_rgba_unmultiplied(size, &picture.rgba), options)
}

/// Position de la bande et rotation des deux bobines.
#[derive(Default)]
pub struct Reels {
    /// Part de la bande passée de la bobine gauche à la droite.
    moved: f32,
    angles: [f32; 2],
}

impl Reels {
    /// Avance l'animation vers `target` ; `turning` fait tourner même si rien n'avance.
    pub fn advance(&mut self, ctx: &egui::Context, target: f32, turning: bool) {
        let gap = target - self.moved;
        if !turning && gap.abs() < 0.001 {
            self.moved = target;
            return;
        }
        let dt = ctx.input(|i| i.stable_dt).min(0.05);
        self.moved += gap.clamp(-1.3 * dt, 1.3 * dt);
        // Une bobine presque vide tourne plus vite, comme dans un magnétoscope.
        let speed = if gap < -0.02 { -900.0 } else { 130.0 };
        let radii = self.radii();
        for (angle, radius) in self.angles.iter_mut().zip(radii) {
            *angle = (*angle + speed / radius * dt) % TAU;
        }
        // 30 images par seconde suffisent, et laissent la carte graphique à la conversion.
        ctx.request_repaint_after(Duration::from_millis(33));
    }

    fn radii(&self) -> [f32; 2] {
        let (core, full) = (length(112.0), length(345.0));
        // La surface, et non le rayon, suit la quantité de bande.
        [1.0 - self.moved, self.moved]
            .map(|part| (core * core + part * (full * full - core * core)).sqrt())
    }
}

pub fn draw(painter: &Painter, pictures: &Pictures, reels: &Reels) {
    let [left, right] = reels.radii();
    // Orientation de départ relevée sur la photo.
    let turned = reels.angles[1] - 186_f32.to_radians();
    glass(painter, pictures, LEFT_GLASS, LEFT_REEL, left, reels.angles[0]);
    glass(painter, pictures, RIGHT_GLASS, RIGHT_REEL, right, turned);
    let whole = Rect::from_min_size(Pos2::ZERO, SIZE);
    let uv = Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0));
    painter.image(pictures.shell.id(), whole, uv, Color32::WHITE);

    // Écrit ici et non sur la coque, pour suivre la version du programme.
    let version = concat!("ConvertMP4 - v", env!("CARGO_PKG_VERSION"));
    let gray = Color32::from_rgb(0xA3, 0xA5, 0xA8);
    let galley = painter.layout_no_wrap(version.to_string(), plain(33.0), gray);
    write(painter, x(855.0), y(87.0), galley, gray);
}

/// Efface du dessin la fente du lien et le logo MP4, inutiles pendant l'installation.
pub fn hide_controls(painter: &Painter, pictures: &Pictures) {
    // Les mêmes stries, prises 75 rangs plus bas sur la coque.
    let slot = area(62.0, 138.5, 1040.0, 112.0);
    let source = area(62.0, 138.5 + 75.0 * 8.2, 1040.0, 112.0);
    let uv = Rect::from_min_max(
        (source.min.to_vec2() / SIZE).to_pos2(),
        (source.max.to_vec2() / SIZE).to_pos2(),
    );
    painter.image(pictures.shell.id(), slot, uv, Color32::WHITE);
    painter.rect_filled(area(530.0, 602.0, 104.0, 59.0), 0.0, Color32::from_rgb(0xFD, 0xFD, 0xFD));
}

/// Ce qu'on voit derrière une vitre ; la coque percée posée dessus en donne la forme.
fn glass(painter: &Painter, pictures: &Pictures, glass: Rect, center: Pos2, tape: f32, angle: f32) {
    let painter = painter.with_clip_rect(glass.intersect(painter.clip_rect()));
    let mut back = Mesh::default();
    let shades = [0xB4, 0xD0, 0xCF, 0xBA].map(Color32::from_gray);
    let corners = [glass.left_top(), glass.right_top(), glass.right_bottom(), glass.left_bottom()];
    for (corner, shade) in corners.into_iter().zip(shades) {
        back.colored_vertex(corner, shade);
    }
    back.add_triangle(0, 1, 2);
    back.add_triangle(0, 2, 3);
    painter.add(back);

    painter.add(tape_disc(center, tape));
    let mut groove = length(130.0);
    while groove < tape - 2.0 {
        painter.circle_stroke(center, groove, Stroke::new(1.0, Color32::from_white_alpha(9)));
        groove += length(22.0);
    }
    painter.circle_stroke(center, tape, Stroke::new(1.5, Color32::from_rgb(0x12, 0x12, 0x14)));

    let mut reel = Mesh::with_texture(pictures.reel.id());
    let half = length(304.0);
    let uv = Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0));
    reel.add_rect_with_uv(Rect::from_center_size(center, Vec2::splat(2.0 * half)), uv, Color32::WHITE);
    reel.rotate(egui::emath::Rot2::from_angle(angle), center);
    painter.add(reel);
}

/// La bande enroulée : presque noire au centre, un peu plus claire au bord.
fn tape_disc(center: Pos2, radius: f32) -> Mesh {
    const STEPS: u32 = 96;
    let mut mesh = Mesh::default();
    mesh.colored_vertex(center, Color32::from_rgb(0x0C, 0x0C, 0x0D));
    for (share, shade) in [(0.8, [0x1B, 0x1B, 0x1D]), (1.0, [0x2B, 0x2B, 0x2E])] {
        for step in 0..STEPS {
            let way = Vec2::angled(step as f32 * TAU / STEPS as f32);
            let [r, g, b] = shade;
            mesh.colored_vertex(center + way * radius * share, Color32::from_rgb(r, g, b));
        }
    }
    for step in 0..STEPS {
        let (a, b) = (1 + step, 1 + (step + 1) % STEPS);
        mesh.add_triangle(0, a, b);
        mesh.add_triangle(a, a + STEPS, b);
        mesh.add_triangle(b, a + STEPS, b + STEPS);
    }
    mesh
}

/// Écrit un texte dont la première ligne de base est à `baseline`.
pub fn write(painter: &Painter, left: f32, baseline: f32, galley: Arc<Galley>, color: Color32) {
    let ascent = galley
        .rows
        .first()
        .and_then(|row| row.glyphs.first().map(|glyph| row.pos.y + glyph.pos.y))
        .unwrap_or_default();
    painter.galley(pos2(left, baseline - ascent), galley, color);
}

// --- Touches ---------------------------------------------------------------------------------

/// Rose allumé pour l'action principale ou le choix actif, gris bombé pour les autres.
#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    Lit,
    Plain,
}

/// Couleurs d'une touche : dégradé (haut, bas), texte, reflet du bord haut.
struct Look {
    top: Color32,
    bottom: Color32,
    text: Color32,
    shine: f32,
    glow: bool,
}

fn look(kind: Kind, response: &Response) -> Look {
    let rgb = |hex: u32| Color32::from_rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8);
    let (top, bottom, text, shine, glow) = if !response.enabled() {
        match kind {
            Kind::Lit => (0x26101A, 0x321722, 0xA0647B, 0.0, false),
            Kind::Plain => (0x3D4043, 0x303336, 0x8B8F94, 0.12, false),
        }
    } else if response.is_pointer_button_down_on() {
        match kind {
            Kind::Lit => (0x1E0510, 0x3F0C20, 0xF0588F, 0.0, false),
            Kind::Plain => (0x2C2F32, 0x45494D, 0xC9CCD0, 0.05, false),
        }
    } else if response.hovered() {
        match kind {
            Kind::Lit => (0x4A0F27, 0x8A2049, 0xFFA9C8, 0.0, true),
            Kind::Plain => (0x8B9095, 0x4E5256, 0xFFFFFF, 0.6, false),
        }
    } else {
        match kind {
            Kind::Lit => (0x33091A, 0x651636, 0xFF86B1, 0.0, true),
            Kind::Plain => (0x74797D, 0x3F4346, 0xF1F2F3, 0.42, false),
        }
    };
    Look {
        top: rgb(top),
        bottom: rgb(bottom),
        text: rgb(text),
        shine,
        glow,
    }
}

/// Touche en gélule, posée dans un creux du plastique.
pub fn key(ui: &mut egui::Ui, rect: Rect, text: &str, kind: Kind, font: f32) -> bool {
    let margin = length(6.0);
    let hole = rect.expand(margin);
    let round = hole.height() / 2.0;
    let light = Color32::from_white_alpha(41);
    ui.painter().rect_filled(hole.translate(vec2(0.0, 1.2)), round, light);
    ui.painter().rect_filled(hole, round, WELL);
    let ends = rect.height() / 2.0;
    bare_key(ui, rect, [ends, ends], text, kind, font).clicked()
}

/// Sélecteur à touches accolées ; rend le choix cliqué.
pub fn selector(ui: &mut egui::Ui, choices: [(&str, bool); 3]) -> Option<usize> {
    ui.painter().rect_filled(SELECTOR, SELECTOR.height() / 2.0, WELL);
    let end = length(24.0);
    let places = [(649.0, 140.0, [end, 0.0]), (792.0, 144.0, [0.0, 0.0]), (939.0, 130.0, [0.0, end])];
    let mut clicked = None;
    for (i, ((text, active), (left, width, ends))) in choices.into_iter().zip(places).enumerate() {
        let kind = if active { Kind::Lit } else { Kind::Plain };
        let rect = area(left, 608.0, width, 48.0);
        if bare_key(ui, rect, ends, text, kind, 31.0).clicked() {
            clicked = Some(i);
        }
    }
    clicked
}

/// Case à cocher sur une ligne de l'étiquette ; `None` : rien à installer. Rend vrai si on clique.
pub fn check_box(ui: &mut egui::Ui, line: usize, text: &str, checked: Option<bool>) -> bool {
    let base = BOX_LINES[line];
    if line == TEXT_LINES.len() {
        // Cette ligne n'est pas imprimée sur l'étiquette.
        let rule = Stroke::new(length(2.5), Color32::from_rgb(0xB5, 0xB8, 0xBB));
        ui.painter().hline(x(537.0)..=x(1070.0), y(627.0), rule);
    }
    let side = length(32.0);
    let square = Rect::from_min_size(pos2(LABEL_LEFT, base - side + length(2.0)), Vec2::splat(side));
    let row = Rect::from_min_max(square.min, pos2(LABEL_LEFT + LABEL_WIDTH, square.bottom()));
    let sense = if checked.is_some() { Sense::click() } else { Sense::hover() };
    let response = ui.interact(row, egui::Id::unique(("case", line)), sense);
    let ink = if checked.is_some() { INK } else { Color32::from_rgb(0x7D, 0x82, 0x87) };
    let painter = ui.painter();
    let round = length(6.0);
    if checked == Some(true) {
        painter.rect_filled(square, round, Color32::from_rgb(0x8A, 0x20, 0x49));
        let at = |h: f32, v: f32| square.min + vec2(h, v) * side;
        let tick = vec![at(0.22, 0.52), at(0.43, 0.73), at(0.79, 0.29)];
        painter.add(Shape::line(tick, Stroke::new(length(5.0), Color32::WHITE)));
    } else {
        painter.rect_stroke(square, round, Stroke::new(length(3.0), ink), StrokeKind::Inside);
    }
    if response.has_focus() || (checked.is_some() && response.hovered()) {
        let ring = Stroke::new(1.0, Color32::from_rgb(0x8A, 0x20, 0x49));
        painter.rect_stroke(square.expand(1.5), round, ring, StrokeKind::Outside);
    }
    let left = square.right() + length(14.0);
    let galley = painter.layout_no_wrap(text.to_string(), plain(31.0), ink);
    write(painter, left, base - length(4.0), galley, ink);
    response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

fn bare_key(
    ui: &mut egui::Ui,
    rect: Rect,
    ends: [f32; 2],
    text: &str,
    kind: Kind,
    font: f32,
) -> Response {
    let response = ui
        .interact(rect, egui::Id::unique(("touche", text)), Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    let look = look(kind, &response);
    let painter = ui.painter();
    let outline = outline(rect, ends);
    let shade = |y: f32| look.top.lerp_to_gamma(look.bottom, (y - rect.top()) / rect.height());

    let mut body = Mesh::default();
    body.colored_vertex(rect.center(), shade(rect.center().y));
    for point in &outline {
        body.colored_vertex(*point, shade(point.y));
    }
    let count = outline.len() as u32;
    for i in 0..count {
        body.add_triangle(0, 1 + i, 1 + (i + 1) % count);
    }
    painter.add(body);
    // Un filet de la couleur du creux adoucit le bord.
    painter.add(Shape::closed_line(outline, Stroke::new(1.2, WELL)));
    if look.shine > 0.0 {
        let inner = rect.shrink(1.3);
        let inside = ends.map(|end| (end - 1.3).max(0.0));
        let shine = look.shine;
        let stroke = PathStroke::new_uv(1.3, move |bounds, at| {
            let fall = 1.0 - (at.y - bounds.top()) / (bounds.height() * 0.6);
            Color32::from_white_alpha((255.0 * shine * fall.clamp(0.0, 1.0)) as u8)
        });
        painter.add(PathShape::closed_line(self::outline(inner, inside), stroke));
    }
    if response.has_focus() {
        let ring = Stroke::new(1.5, Color32::WHITE);
        painter.add(Shape::closed_line(
            self::outline(rect.shrink(3.0), ends.map(|end| (end - 3.0).max(0.0))),
            ring,
        ));
    }

    let galley = painter.layout_no_wrap(text.to_string(), bold(length(font)), look.text);
    let sunk = if response.is_pointer_button_down_on() { 1.0 } else { 0.0 };
    let baseline = rect.center().y + length(font) * 0.35 + sunk;
    let left = rect.center().x - galley.size().x / 2.0;
    let tinted = |offset: Vec2, color: Color32| {
        let galley = painter.layout_no_wrap(text.to_string(), bold(length(font)), color);
        write(painter, left + offset.x, baseline + offset.y, galley, color);
    };
    if look.glow {
        for (distance, alpha) in [(4.0, 0.03), (2.4, 0.04)] {
            for step in 0..8 {
                let way = Vec2::angled(step as f32 * TAU / 8.0);
                tinted(way * distance, PINK.gamma_multiply(alpha));
            }
        }
    }
    tinted(vec2(0.0, -1.0), Color32::from_black_alpha(150));
    write(painter, left, baseline, galley, look.text);
    response
}

/// Contour d'une touche ; `ends` donne le rayon des bouts gauche et droit (0 : bout droit).
fn outline(rect: Rect, ends: [f32; 2]) -> Vec<Pos2> {
    const STEPS: usize = 10;
    let mut points = Vec::new();
    let mut corner = |center: Pos2, radius: f32, start: f32| {
        if radius <= 0.0 {
            points.push(center);
            return;
        }
        for step in 0..=STEPS {
            let angle = (start + step as f32 / STEPS as f32) * TAU / 4.0;
            points.push(center + Vec2::angled(angle) * radius);
        }
    };
    let [l, r] = ends.map(|end| end.min(rect.height() / 2.0));
    corner(rect.right_bottom() - vec2(r, r), r, 0.0);
    corner(rect.left_bottom() + vec2(l, -l), l, 1.0);
    corner(rect.left_top() + vec2(l, l), l, 2.0);
    corner(rect.right_top() + vec2(-r, r), r, 3.0);
    // Dans une gélule, deux coins se rejoignent au même point.
    points.dedup_by(|a, b| a.distance(*b) < 0.01);
    points
}

/// Contour rose du champ quand on y écrit.
pub fn field_ring(painter: &Painter) {
    let ring = Stroke::new(1.5, PINK.gamma_multiply(0.75));
    painter.rect_stroke(FIELD, FIELD.height() / 2.0, ring, StrokeKind::Inside);
}

/// Réduire et fermer, dans le coin du volet.
pub fn window_buttons(ui: &mut egui::Ui) {
    let make = |ui: &mut egui::Ui, center: f32, name: &str| {
        let rect = Rect::from_center_size(pos2(x(center), y(68.0)), vec2(27.0, 23.0));
        ui.interact(rect, egui::Id::unique(name), Sense::click()).on_hover_text(name)
    };
    let reduce = make(ui, 1461.0, "Réduire");
    let close = make(ui, 1536.0, "Fermer");
    for (response, hover) in [(&reduce, Color32::from_gray(0x55)), (&close, RED)] {
        if response.hovered() || response.has_focus() {
            ui.painter().rect_filled(response.rect, CornerRadius::same(5), hover);
        }
    }
    let line = Stroke::new(2.0, Color32::from_rgb(0xDC, 0xDD, 0xDF));
    let center = reduce.rect.center() + vec2(0.0, 5.0);
    ui.painter().line_segment([center - vec2(5.0, 0.0), center + vec2(5.0, 0.0)], line);
    let center = close.rect.center();
    for half in [vec2(5.0, 5.0), vec2(5.0, -5.0)] {
        ui.painter().line_segment([center - half, center + half], line);
    }
    if reduce.clicked() {
        ui.ctx().send_viewport_cmd(egui::ViewportCommand::Minimized(true));
    }
    if close.clicked() {
        ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
    }
}

/// La roue des réglages, à côté de « réduire ». `active` : ses écrans sont ouverts ; `news` : une
/// mise à jour attend. Rend vrai si on clique.
pub fn gear(ui: &mut egui::Ui, active: bool, news: bool) -> bool {
    const TEETH: usize = 8;
    let center = pos2(x(1386.0), y(68.0));
    let name = if news { "Mises à jour disponibles" } else { "Mises à jour" };
    let rect = Rect::from_center_size(center, vec2(27.0, 23.0));
    let response = ui.interact(rect, egui::Id::unique("réglages"), Sense::click()).on_hover_text(name);
    let painter = ui.painter();
    if response.hovered() || response.has_focus() {
        painter.rect_filled(rect, CornerRadius::same(5), Color32::from_gray(0x55));
    }
    let color = if active { PINK } else { Color32::from_rgb(0xDC, 0xDD, 0xDF) };
    let stroke = Stroke::new(1.6, color);
    let radius = length(17.0);
    let mut points = Vec::new();
    for tooth in 0..TEETH {
        let middle = tooth as f32 * TAU / TEETH as f32;
        for (angle, share) in [(-0.27, 0.72), (-0.17, 1.0), (0.17, 1.0), (0.27, 0.72)] {
            points.push(center + Vec2::angled(middle + angle) * radius * share);
        }
    }
    painter.add(Shape::closed_line(points, stroke));
    painter.circle_stroke(center, radius * 0.28, stroke);
    if news {
        painter.circle_filled(center + vec2(length(19.0), -length(19.0)), length(8.0), PINK);
    }
    response.clicked()
}

/// Police du texte de l'étiquette et du champ.
pub fn plain(photo: f32) -> FontId {
    FontId::proportional(length(photo))
}

/// La cassette en tout petit, pour la barre des tâches.
pub fn icon() -> egui::IconData {
    const SIZE: i32 = 64;
    let mut rgba = Vec::with_capacity((SIZE * SIZE * 4) as usize);
    for y in 0..SIZE {
        for x in 0..SIZE {
            let within = |l, t, r, b| (l..r).contains(&x) && (t..b).contains(&y);
            // Triangle « lecture » rose au milieu de l'étiquette.
            let play = x >= 26 && (y - 33).abs() * 14 <= (40 - x) * 8;
            let color = if !within(1, 14, 63, 50) {
                Color32::TRANSPARENT
            } else if play {
                Color32::from_rgb(0xEA, 0x4C, 0x89)
            } else if within(20, 24, 44, 42) {
                Color32::WHITE
            } else if within(5, 24, 17, 42) || within(47, 24, 59, 42) {
                Color32::from_gray(0xC8)
            } else {
                Color32::from_gray(0x2C)
            };
            rgba.extend_from_slice(&color.to_array());
        }
    }
    egui::IconData {
        rgba,
        width: SIZE as u32,
        height: SIZE as u32,
    }
}
