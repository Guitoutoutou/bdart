use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use eframe::egui::{
    self, Align, Color32, ColorImage, CornerRadius, Key, Layout, Margin, Pos2, Rect,
    RichText, Sense, Stroke, StrokeKind, TextureHandle, TextureOptions, Vec2,
};

use crate::canvas::{BrushKind, BrushSettings, Document, MAX_FRAMES, Orientation};
use crate::print::{self, PrintOutcome};

// Colours of the interface (dark, calm, like a painting studio).
const BG_PANEL: Color32 = Color32::from_rgb(0x2f, 0x31, 0x35);
const BG_DARK: Color32 = Color32::from_rgb(0x22, 0x23, 0x26);
const BG_CANVAS: Color32 = Color32::from_rgb(0x3a, 0x3c, 0x41);
const ACCENT: Color32 = Color32::from_rgb(0x3d, 0x8b, 0xe0);
const TEXT_DIM: Color32 = Color32::from_rgb(0xa8, 0xab, 0xb2);

/// Black, greys and white, shown above the colour wheel.
const NEUTRALS: [(u8, u8, u8, &str); 5] = [
    (0x00, 0x00, 0x00, "Noir"),
    (0x55, 0x55, 0x55, "Gris foncé"),
    (0x99, 0x99, 0x99, "Gris"),
    (0xd4, 0xd4, 0xd4, "Gris clair"),
    (0xff, 0xff, 0xff, "Blanc"),
];

const HUE_NAMES: [&str; 12] = [
    "Rouge", "Orange", "Jaune", "Vert-jaune", "Vert", "Vert d'eau",
    "Cyan", "Azur", "Bleu", "Violet", "Magenta", "Rose",
];
const SHADE_NAMES: [&str; 5] = ["très foncé", "foncé", "vif", "clair", "pâle"];

/// 60 colours in colour-wheel order: 12 hues (every 30°), each in 5 shades.
fn wheel_palette() -> Vec<(Color32, String)> {
    let shades: [(f32, f32); 5] = [(0.80, 0.24), (0.85, 0.36), (0.90, 0.50), (0.85, 0.66), (0.80, 0.82)];
    let mut out = Vec::with_capacity(60);
    for (h, hue_name) in HUE_NAMES.iter().enumerate() {
        for (k, (sat, light)) in shades.iter().enumerate() {
            let c = hsl(h as f32 * 30.0, *sat, *light);
            out.push((c, format!("{hue_name} {}", SHADE_NAMES[k])));
        }
    }
    out
}

fn hsl(h: f32, s: f32, l: f32) -> Color32 {
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let hp = h / 60.0;
    let x = c * (1.0 - (hp % 2.0 - 1.0).abs());
    let (r, g, b) = match hp as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let m = l - c / 2.0;
    let f = |v: f32| ((v + m) * 255.0).round().clamp(0.0, 255.0) as u8;
    Color32::from_rgb(f(r), f(g), f(b))
}

const SIZE_PRESETS: [f32; 4] = [5.0, 15.0, 30.0, 80.0];
/// Hauteur réservée au chronomètre sous la liste des calques.
const TIMER_H: f32 = 150.0;
const ALERT: Color32 = Color32::from_rgb(0xff, 0x6b, 0x6b);
/// Zoom fixe (non réglable) de la page A4 en paysage ; 63 % en plein écran.
const DEFAULT_ZOOM: f32 = 0.62;
const FULLSCREEN_ZOOM: f32 = 0.63;
const ZOOM_MIN: f32 = 0.05;
const ZOOM_MAX: f32 = 16.0;

/// Action destructive qui attend une confirmation.
#[derive(Clone, Copy, PartialEq)]
enum Confirm {
    /// Remise à zéro complète (comme F5).
    Reset,
    DeleteFrame,
}

pub struct AtelierApp {
    doc: Document,
    // animation
    playing: bool,
    fps: u32,
    next_flip: f64,
    shown_frame: usize,
    /// Montrer l'image précédente à 50 % (hors lecture).
    onion: bool,
    onion_tex: Option<TextureHandle>,
    confirm: Option<Confirm>,
    texture: Option<TextureHandle>,
    brush: BrushKind,
    sizes: [f32; 2], // remembered size per brush
    palette: Vec<(Color32, String)>,
    opacity: f32,
    color: Color32,
    zoom: f32,
    pan: Vec2,
    status: Option<(String, f64)>,
    renaming: Option<usize>,
    hwnd: isize,
    // chronomètre (compte à rebours réglable)
    timer_total: f64,
    timer_left: f64,
    /// Heure (horloge egui) à laquelle le décompte se termine ; `None` si à l'arrêt.
    timer_end: Option<f64>,
    /// Heure à laquelle le temps a été écoulé (pour faire clignoter l'affichage).
    timer_done: Option<f64>,
    // --screenshot support
    screenshot_path: Option<PathBuf>,
    frame_count: u32,
    shot: Arc<Mutex<Option<Arc<ColorImage>>>>,
    shot_requested: bool,
}

impl AtelierApp {
    pub fn new(cc: &eframe::CreationContext<'_>, screenshot_path: Option<PathBuf>) -> Self {
        setup_style(&cc.egui_ctx);
        Self {
            doc: Document::new(Orientation::Paysage),
            playing: false,
            fps: 8,
            next_flip: 0.0,
            shown_frame: usize::MAX,
            onion: true,
            onion_tex: None,
            confirm: None,
            texture: None,
            brush: BrushKind::Stylo,
            sizes: [5.0, 30.0],
            palette: wheel_palette(),
            opacity: 1.0,
            color: Color32::BLACK,
            zoom: DEFAULT_ZOOM,
            pan: Vec2::ZERO,
            status: None,
            renaming: None,
            hwnd: window_handle(cc),
            timer_total: 10.0 * 60.0,
            timer_left: 10.0 * 60.0,
            timer_end: None,
            timer_done: None,
            screenshot_path,
            frame_count: 0,
            shot: Arc::new(Mutex::new(None)),
            shot_requested: false,
        }
    }

    fn brush_index(&self) -> usize {
        BrushKind::ALL.iter().position(|b| *b == self.brush).unwrap_or(0)
    }
    fn size(&self) -> f32 {
        self.sizes[self.brush_index()]
    }
    fn size_mut(&mut self) -> &mut f32 {
        let i = self.brush_index();
        &mut self.sizes[i]
    }

    fn settings(&self) -> BrushSettings {
        BrushSettings {
            kind: self.brush,
            size: self.size(),
            opacity: self.opacity,
            color: [self.color.r(), self.color.g(), self.color.b()],
        }
    }

    fn set_status(&mut self, ctx: &egui::Context, msg: impl Into<String>) {
        self.status = Some((msg.into(), ctx.input(|i| i.time) + 5.0));
    }

    // ------------------------------------------------------------------ chronomètre

    /// Règle la durée (en minutes) et remet le chronomètre à zéro.
    fn timer_set_minutes(&mut self, minutes: u32) {
        self.timer_total = minutes.clamp(1, 180) as f64 * 60.0;
        self.timer_reset();
    }

    fn timer_reset(&mut self) {
        self.timer_left = self.timer_total;
        self.timer_end = None;
        self.timer_done = None;
    }

    /// Met à jour le temps restant. L'horloge est absolue : le décompte continue
    /// même si la fenêtre (ou l'onglet) est en arrière-plan.
    fn timer_tick(&mut self, ctx: &egui::Context) {
        let now = ctx.input(|i| i.time);
        if let Some(end) = self.timer_end {
            self.timer_left = (end - now).max(0.0);
            if self.timer_left <= 0.0 {
                self.timer_end = None;
                self.timer_done = Some(now);
                self.set_status(ctx, "Temps écoulé !");
                crate::sound::chime();
            } else {
                ctx.request_repaint_after(std::time::Duration::from_millis(200));
            }
        }
        // L'affichage clignote jusqu'à ce qu'on remette le chronomètre à zéro ou qu'on le relance.
        if self.timer_done.is_some() {
            ctx.request_repaint_after(std::time::Duration::from_millis(250));
        }
    }

    /// Temps écoulé : `Some(true/false)` en alternance (clignotement), `None` sinon.
    /// Le clignotement dure jusqu'à la remise à zéro du chronomètre.
    fn flash_phase(&self, now: f64) -> Option<bool> {
        self.timer_done.map(|t| (((now - t) * 1.6) as i64) % 2 == 0)
    }

    fn timer_panel(&mut self, ui: &mut egui::Ui) {
        section_title(ui, "Chronomètre");
        let now = ui.input(|i| i.time);
        let running = self.timer_end.is_some();
        // Temps écoulé : le cadre clignote (rouge doux / sombre) sans arrêt jusqu'à la remise à zéro.
        let flashing = self.flash_phase(now) == Some(true);
        let secs = self.timer_left.ceil() as u64;
        let (color, bg) = if self.timer_done.is_some() {
            if flashing {
                (Color32::WHITE, ALERT.gamma_multiply(0.75))
            } else {
                (ALERT, BG_DARK)
            }
        } else if running && secs <= 10 {
            (Color32::from_rgb(0xff, 0xb3, 0x4f), Color32::TRANSPARENT)
        } else if running {
            (Color32::WHITE, Color32::TRANSPARENT)
        } else {
            (Color32::from_gray(210), Color32::TRANSPARENT)
        };
        ui.vertical_centered(|ui| {
            egui::Frame::new()
                .fill(bg)
                .corner_radius(8)
                .inner_margin(Margin::symmetric(14, 2))
                .show(ui, |ui| {
                    ui.label(
                        RichText::new(format!("{:02}:{:02}", secs / 60, secs % 60))
                            .size(34.0)
                            .strong()
                            .color(color),
                    );
                });
        });
        ui.add_space(2.0);

        // Réglage de la durée (impossible pendant le décompte).
        ui.horizontal(|ui| {
            ui.add_space(((ui.available_width() - 150.0) / 2.0).max(0.0));
            let before = (self.timer_total / 60.0).round() as u32;
            let mut mins = before;
            ui.add_enabled_ui(!running, |ui| {
                if ui.button(" − ").on_hover_text("Retirer 1 minute").clicked() {
                    mins = mins.saturating_sub(1);
                }
                ui.add(egui::DragValue::new(&mut mins).range(1..=180).speed(0.1).suffix(" min"))
                    .on_hover_text("Durée : glissez ou double-cliquez pour écrire");
                if ui.button(" + ").on_hover_text("Ajouter 1 minute").clicked() {
                    mins += 1;
                }
            });
            if mins != before {
                self.timer_set_minutes(mins);
            }
        });
        ui.add_space(4.0);

        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
            let w = ((ui.available_width() - 6.0) / 2.0).floor();
            let paused = !running && self.timer_left > 0.0 && self.timer_left < self.timer_total;
            let label = if running {
                "Pause"
            } else if paused {
                "Reprendre"
            } else {
                "Démarrer"
            };
            let mut start = egui::Button::new(RichText::new(label).strong().color(Color32::WHITE))
                .min_size(Vec2::new(w, 28.0));
            if !running {
                start = start.fill(ACCENT);
            }
            let time_up = self.timer_done.is_some();
            if ui
                .add_enabled(!time_up, start)
                .on_hover_text(if time_up {
                    "Appuyez sur « Remise à zéro » pour arrêter le clignotement"
                } else {
                    "Lancer ou mettre en pause le chronomètre"
                })
                .clicked()
            {
                if let Some(end) = self.timer_end {
                    self.timer_left = (end - now).max(0.0);
                    self.timer_end = None;
                } else {
                    if self.timer_left <= 0.0 || self.timer_done.is_some() {
                        self.timer_left = self.timer_total;
                    }
                    self.timer_done = None;
                    self.timer_end = Some(now + self.timer_left);
                }
            }
            let mut reset_btn = egui::Button::new("Remise à zéro").min_size(Vec2::new(w, 28.0));
            if time_up {
                reset_btn = egui::Button::new(RichText::new("Remise à zéro").strong().color(Color32::WHITE))
                    .min_size(Vec2::new(w, 28.0))
                    .fill(ALERT.gamma_multiply(0.7));
            }
            if ui
                .add(reset_btn)
                .on_hover_text("Revenir à la durée choisie")
                .clicked()
            {
                self.timer_reset();
            }
        });
    }

    /// Le zoom n'est pas réglable et la page reste centrée : 62 % en paysage
    /// (63 % en plein écran) ; en portrait, la page entière (elle est plus haute).
    fn apply_zoom(&mut self, ctx: &egui::Context, view: Rect) {
        self.pan = Vec2::ZERO;
        if self.doc.orientation == Orientation::Paysage {
            self.zoom = if is_fullscreen(ctx) { FULLSCREEN_ZOOM } else { DEFAULT_ZOOM };
        } else if view.width() > 50.0 {
            self.fit(view);
        }
    }

    fn fit(&mut self, view: Rect) {
        let margin = 40.0;
        let zx = (view.width() - margin * 2.0) / self.doc.w as f32;
        let zy = (view.height() - margin * 2.0) / self.doc.h as f32;
        self.zoom = zx.min(zy).clamp(ZOOM_MIN, ZOOM_MAX);
        self.pan = Vec2::ZERO;
    }

    fn do_print(&mut self, ctx: &egui::Context) {
        self.doc.end_stroke();
        self.doc.update_composite();
        let landscape = self.doc.orientation == Orientation::Paysage;
        match print::print_image(self.hwnd, self.doc.w, self.doc.h, &self.doc.composite, landscape) {
            Ok(PrintOutcome::Printed) => self.set_status(ctx, "Dessin envoyé à l'imprimante."),
            Ok(PrintOutcome::Opened) => self.set_status(ctx, "Fenêtre d'impression ouverte."),
            Ok(PrintOutcome::Cancelled) => self.set_status(ctx, "Impression annulée."),
            Err(e) => self.set_status(ctx, e),
        }
    }

    fn sync_texture(&mut self, ctx: &egui::Context) {
        let opts = texture_opts();
        if self.doc.size_changed || self.texture.is_none() {
            self.doc.size_changed = false;
            self.doc.dirty = Some(self.doc.full_rect());
            self.doc.update_composite();
            let full = self.doc.full_rect();
            let img = ColorImage::from_rgba_unmultiplied(
                [self.doc.w, self.doc.h],
                &self.doc.composite_rect_rgba(full),
            );
            self.texture = Some(ctx.load_texture("page", img, opts));
            return;
        }
        if let Some(r) = self.doc.update_composite() {
            let img = ColorImage::from_rgba_unmultiplied(
                Document::rect_size(r),
                &self.doc.composite_rect_rgba(r),
            );
            if let Some(t) = &mut self.texture {
                t.set_partial([r.x0, r.y0], img, opts);
            }
        }
    }

    // ------------------------------------------------------------------ panels

    fn toolbar(&mut self, ui: &mut egui::Ui, _view: Rect) {
        ui.horizontal_centered(|ui| {
            ui.label(RichText::new("Atelier").strong().size(17.0).color(ACCENT));
            ui.add_space(14.0);
            ui.separator();

            ui.label(RichText::new("Format").color(TEXT_DIM));
            let portrait = self.doc.orientation == Orientation::Portrait;
            if ui
                .add(egui::Button::selectable(portrait, "Portrait"))
                .on_hover_text("Page A4 verticale")
                .clicked()
            {
                self.doc.set_orientation(Orientation::Portrait);
            }
            if ui
                .add(egui::Button::selectable(!portrait, "Paysage"))
                .on_hover_text("Page A4 horizontale")
                .clicked()
            {
                self.doc.set_orientation(Orientation::Paysage);
            }
            ui.separator();

            if ui
                .add_enabled(self.doc.can_undo(), egui::Button::new("Annuler"))
                .on_hover_text("Touche Z")
                .clicked()
            {
                self.doc.undo();
            }
            if ui
                .add_enabled(self.doc.can_redo(), egui::Button::new("Rétablir"))
                .on_hover_text("Ctrl + Y")
                .clicked()
            {
                self.doc.redo();
            }

            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let full = is_fullscreen(ui.ctx());
                let print_btn = egui::Button::new(
                    RichText::new("Imprimer").color(Color32::WHITE).strong(),
                )
                .fill(ACCENT)
                .min_size(Vec2::new(110.0, 28.0));
                if ui.add(print_btn).on_hover_text("Imprimer le dessin (Ctrl + P)").clicked() {
                    let ctx = ui.ctx().clone();
                    self.do_print(&ctx);
                }
                let label = if full { "Quitter le plein écran" } else { "Plein écran" };
                if ui
                    .add(egui::Button::selectable(full, label).min_size(Vec2::new(0.0, 28.0)))
                    .on_hover_text("F11 (Échap pour quitter)")
                    .clicked()
                {
                    let ctx = ui.ctx().clone();
                    self.toggle_fullscreen(&ctx);
                }
                if ui
                    .add(egui::Button::new("Remettre à zéro").min_size(Vec2::new(0.0, 28.0)))
                    .on_hover_text("Tout remettre comme au démarrage : page vide, calques, images, chronomètre")
                    .clicked()
                {
                    self.confirm = Some(Confirm::Reset);
                }
            });
        });
    }

    /// Remise à zéro complète, comme un rechargement de la page (F5) : page blanche en
    /// paysage, calques d'origine (noms, ordre), une seule image, pinceau, couleur,
    /// tailles et chronomètre comme au démarrage.
    fn reset_all(&mut self, ctx: &egui::Context) {
        self.doc = Document::new(Orientation::Paysage);
        self.playing = false;
        self.fps = 8;
        self.next_flip = 0.0;
        self.shown_frame = usize::MAX;
        self.renaming = None;
        self.brush = BrushKind::Stylo;
        self.sizes = [5.0, 30.0];
        self.opacity = 1.0;
        self.color = Color32::BLACK;
        self.timer_total = 10.0 * 60.0;
        self.timer_reset();
        self.set_status(ctx, "Tout a été remis à zéro.");
    }

    /// Fenêtre « Êtes-vous sûr ? » pour les actions qu'on ne peut pas annuler.
    fn confirm_dialog(&mut self, ctx: &egui::Context) {
        let Some(what) = self.confirm else { return };
        let (title, text, yes) = match what {
            Confirm::Reset => (
                "Remettre à zéro ?",
                "Tout est effacé et remis comme au démarrage : dessin, calques (noms et
ordre), images de l'animation, couleur, tailles et chronomètre.
Cette action ne peut pas être annulée.",
                "Oui, tout remettre à zéro",
            ),
            Confirm::DeleteFrame => (
                "Supprimer cette image ?",
                "L'image affichée sera supprimée de l'animation.
Cette action ne peut pas être annulée.",
                "Oui, supprimer",
            ),
        };
        let mut run = false;
        let mut cancel = false;
        egui::Window::new(title)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
            .show(ctx, |ui| {
                ui.label(text);
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    let ok = egui::Button::new(RichText::new(yes).strong().color(Color32::WHITE))
                        .fill(ALERT.gamma_multiply(0.6));
                    if ui.add(ok).clicked() {
                        run = true;
                    }
                    if ui.button("Annuler").clicked() {
                        cancel = true;
                    }
                });
            });
        if ctx.input(|i| i.key_pressed(Key::Escape)) {
            cancel = true;
        }
        if run {
            match what {
                Confirm::Reset => self.reset_all(ctx),
                Confirm::DeleteFrame => self.doc.delete_frame(),
            }
            self.confirm = None;
        } else if cancel {
            self.confirm = None;
        }
    }

    // ------------------------------------------------------------------ animation

    fn goto_frame(&mut self, i: usize) {
        self.doc.goto_frame(i);
    }

    fn add_frame(&mut self, ctx: &egui::Context, copy: bool) {
        if !self.doc.add_frame(copy) {
            self.set_status(ctx, format!("Maximum : {MAX_FRAMES} images."));
        }
    }

    /// Lecture de l'animation en boucle, à `fps` images par seconde.
    fn play_tick(&mut self, ctx: &egui::Context) {
        if !self.playing {
            return;
        }
        let n = self.doc.frame_count();
        if n < 2 {
            self.playing = false;
            return;
        }
        let now = ctx.input(|i| i.time);
        if now >= self.next_flip {
            let next = (self.doc.current_frame() + 1) % n;
            self.doc.goto_frame(next);
            self.next_flip = now + 1.0 / self.fps.max(1) as f64;
        }
        ctx.request_repaint_after(std::time::Duration::from_secs_f64((self.next_flip - now).clamp(0.005, 1.0)));
    }

    fn frames_bar(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let n = self.doc.frame_count();
        let cur = self.doc.current_frame();
        ui.horizontal_centered(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            ui.label(RichText::new("ANIMATION").size(11.5).strong().color(TEXT_DIM));

            if ui.add_enabled(cur > 0, egui::Button::new(" < ")).on_hover_text("Image précédente (flèche gauche)").clicked() {
                self.goto_frame(cur - 1);
            }
            let (label, tip) = if self.playing {
                ("Arrêter", "Arrêter la lecture")
            } else {
                ("Lecture", "Jouer l'animation en boucle")
            };
            if ui.add_enabled(n > 1, egui::Button::new(label).min_size(Vec2::new(66.0, 0.0))).on_hover_text(tip).clicked() {
                self.playing = !self.playing;
                self.next_flip = 0.0;
            }
            if ui.add_enabled(cur + 1 < n, egui::Button::new(" > ")).on_hover_text("Image suivante (flèche droite)").clicked() {
                self.goto_frame(cur + 1);
            }
            ui.label(RichText::new(format!("{} / {}", cur + 1, n)).strong());

            ui.add_enabled_ui(!self.playing, |ui| {
                let can_add = n < MAX_FRAMES;
                if ui
                    .add_enabled(can_add, egui::Button::new("+ Image"))
                    .on_hover_text(format!("Nouvelle image blanche après celle-ci (jusqu'à {MAX_FRAMES})"))
                    .clicked()
                {
                    self.add_frame(&ctx, false);
                }
                if ui
                    .add_enabled(can_add, egui::Button::new("Dupliquer"))
                    .on_hover_text("Nouvelle image : copie de celle-ci")
                    .clicked()
                {
                    self.add_frame(&ctx, true);
                }
                if ui
                    .add_enabled(n > 1, egui::Button::new("Supprimer"))
                    .on_hover_text("Supprimer l'image affichée")
                    .clicked()
                {
                    self.confirm = Some(Confirm::DeleteFrame);
                }
            });
            if ui
                .add(egui::Button::selectable(self.onion, "Image d'avant"))
                .on_hover_text("Voir l'image précédente à 50 % pour dessiner la suivante (pas pendant la lecture)")
                .clicked()
            {
                self.onion = !self.onion;
                self.doc.onion_dirty = true;
            }
            ui.add(egui::DragValue::new(&mut self.fps).range(1..=24).speed(0.1).suffix(" img/s"))
                .on_hover_text("Vitesse de lecture");
            ui.separator();

            // Liste des images (défile s'il y en a beaucoup).
            let scroll_now = self.shown_frame != cur;
            self.shown_frame = cur;
            egui::ScrollArea::horizontal().auto_shrink([false, true]).show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 3.0;
                    for i in 0..n {
                        let r = ui.add(
                            egui::Button::selectable(i == cur, format!("{}", i + 1))
                                .min_size(Vec2::new(30.0, 24.0)),
                        );
                        if i == cur && scroll_now {
                            r.scroll_to_me(Some(Align::Center));
                        }
                        if r.clicked() {
                            self.goto_frame(i);
                        }
                    }
                });
            });
        });
    }

    fn toggle_fullscreen(&mut self, ctx: &egui::Context) {
        set_fullscreen(ctx, !is_fullscreen(ctx));
    }

    fn brushes_panel(&mut self, ui: &mut egui::Ui) {
        section_title(ui, "Pinceaux");
        for kind in BrushKind::ALL {
            let selected = self.brush == kind;
            let (rect, resp) =
                ui.allocate_exact_size(Vec2::new(ui.available_width(), 38.0), Sense::click());
            let p = ui.painter();
            if selected {
                p.rect_filled(rect, 6, ACCENT.gamma_multiply(0.35));
                p.rect_stroke(rect, 6, Stroke::new(1.0, ACCENT), StrokeKind::Inside);
            } else if resp.hovered() {
                p.rect_filled(rect, 6, Color32::from_white_alpha(12));
            }
            let icon = Rect::from_center_size(
                Pos2::new(rect.left() + 24.0, rect.center().y),
                Vec2::splat(26.0),
            );
            draw_brush_icon(p, icon, kind, self.color);
            p.text(
                Pos2::new(rect.left() + 46.0, rect.center().y),
                egui::Align2::LEFT_CENTER,
                kind.name(),
                egui::FontId::proportional(14.5),
                if selected { Color32::WHITE } else { Color32::from_gray(220) },
            );
            if resp.on_hover_text(kind.hint()).clicked() {
                self.brush = kind;
            }
        }

        ui.add_space(14.0);
        section_title(ui, "Taille");
        let mut size = self.size();
        ui.spacing_mut().slider_width = ui.available_width() - 84.0;
        if ui
            .add(egui::Slider::new(&mut size, 1.0..=200.0).logarithmic(true).suffix(" px").max_decimals(0))
            .on_hover_text("Glissez pour choisir n'importe quelle taille")
            .changed()
        {
            *self.size_mut() = size.round().max(1.0);
        }
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(5.0, 5.0);
            let cell = ((ui.available_width() - 5.0 * 3.0) / 4.0).floor();
            for s in SIZE_PRESETS {
                let (rect, resp) = ui.allocate_exact_size(Vec2::new(cell, 62.0), Sense::click());
                let sel = (self.size() - s).abs() < 0.5;
                let p = ui.painter();
                p.rect_filled(
                    rect,
                    5,
                    if sel { ACCENT.gamma_multiply(0.45) } else if resp.hovered() { Color32::from_white_alpha(20) } else { BG_DARK },
                );
                let r = 2.0 + (s / 80.0).sqrt() * 12.0;
                p.circle_filled(rect.center() - Vec2::new(0.0, 8.0), r, Color32::from_gray(230));
                p.text(
                    Pos2::new(rect.center().x, rect.bottom() - 9.0),
                    egui::Align2::CENTER_CENTER,
                    format!("{s:.0} px"),
                    egui::FontId::proportional(12.5),
                    if sel { Color32::WHITE } else { TEXT_DIM },
                );
                if resp.on_hover_text(format!("Taille {s:.0} px")).clicked() {
                    *self.size_mut() = s;
                }
            }
        });

    }

    fn colors_panel(&mut self, ui: &mut egui::Ui) {
        section_title(ui, "Couleur");
        ui.horizontal(|ui| {
            let (rect, _) = ui.allocate_exact_size(Vec2::new(46.0, 36.0), Sense::hover());
            let p = ui.painter();
            p.rect_filled(rect, 6, self.color);
            p.rect_stroke(rect, 6, Stroke::new(1.5, Color32::from_gray(200)), StrokeKind::Inside);
            ui.vertical(|ui| {
                let name = NEUTRALS
                    .iter()
                    .find(|(r, g, b, _)| Color32::from_rgb(*r, *g, *b) == self.color)
                    .map(|c| c.3.to_string())
                    .or_else(|| self.palette.iter().find(|(c, _)| *c == self.color).map(|c| c.1.clone()))
                    .unwrap_or_else(|| "Personnalisée".into());
                ui.label(RichText::new(name).strong());
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Autre :").color(TEXT_DIM));
                    ui.color_edit_button_srgba(&mut self.color);
                });
            });
        });
        ui.add_space(8.0);

        let cols = 5;
        let gap = 4.0;
        let cell = ((ui.available_width() - gap * (cols as f32 - 1.0)) / cols as f32).floor();
        let cell_h = ((ui.available_height() - 30.0 - gap * 13.0) / 13.0).clamp(14.0, cell);
        let mut picked = None;
        // neutrals row, then 12 rows following the colour wheel (dark -> pale)
        let mut rows: Vec<Vec<(Color32, String)>> = vec![NEUTRALS
            .iter()
            .map(|(r, g, b, n)| (Color32::from_rgb(*r, *g, *b), n.to_string()))
            .collect()];
        for chunk in self.palette.chunks(cols) {
            rows.push(chunk.to_vec());
        }
        for (ri, row) in rows.iter().enumerate() {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(gap, gap);
                for (c, name) in row {
                    let (rect, resp) = ui.allocate_exact_size(Vec2::new(cell, cell_h), Sense::click());
                    let p = ui.painter();
                    let selected = *c == self.color;
                    let rr = if resp.hovered() { rect.expand(1.5) } else { rect };
                    p.rect_filled(rr, 4, *c);
                    p.rect_stroke(rr, 4, Stroke::new(1.0, Color32::from_black_alpha(90)), StrokeKind::Inside);
                    if selected {
                        p.rect_stroke(rect.expand(2.0), 5, Stroke::new(2.0, Color32::WHITE), StrokeKind::Outside);
                    }
                    if resp.on_hover_text(name).clicked() {
                        picked = Some(*c);
                    }
                }
            });
            if ri == 0 {
                ui.add_space(6.0);
            }
            ui.add_space(gap - ui.spacing().item_spacing.y);
        }
        if let Some(c) = picked {
            self.color = c;
            if self.brush == BrushKind::Gomme {
                self.brush = BrushKind::Stylo;
            }
        }
    }

    fn layers_panel(&mut self, ui: &mut egui::Ui) {
        section_title(ui, "Calques");
        ui.horizontal(|ui| {
            if ui.button("+ Ajouter").on_hover_text("Nouveau calque au-dessus du calque actif").clicked() {
                self.doc.end_stroke();
                self.doc.add_layer();
            }
            let can_delete = self.doc.layers.len() > 1;
            if ui
                .add_enabled(can_delete, egui::Button::new("Supprimer"))
                .on_hover_text("Supprimer le calque actif")
                .clicked()
            {
                self.doc.end_stroke();
                self.doc.delete_active_layer();
                self.renaming = None;
            }
            let top = self.doc.active + 1 >= self.doc.layers.len();
            if arrow_button(ui, true, !top).on_hover_text("Monter le calque").clicked() {
                self.doc.move_active_layer(true);
                self.renaming = None;
            }
            if arrow_button(ui, false, self.doc.active > 0)
                .on_hover_text("Descendre le calque")
                .clicked()
            {
                self.doc.move_active_layer(false);
                self.renaming = None;
            }
        });
        ui.add_space(6.0);

        let n = self.doc.layers.len();
        egui::ScrollArea::vertical().max_height((ui.available_height() - 4.0 - TIMER_H).max(60.0)).auto_shrink([false, true]).show(ui, |ui| {
            for idx in (0..n).rev() {
                let active = idx == self.doc.active;
                let frame = egui::Frame::new()
                    .fill(if active { ACCENT.gamma_multiply(0.35) } else { BG_DARK })
                    .stroke(if active { Stroke::new(1.0, ACCENT) } else { Stroke::NONE })
                    .corner_radius(6)
                    .inner_margin(Margin::symmetric(6, 4));
                let resp = frame
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width() - 12.0);
                        ui.horizontal(|ui| {
                            let vis = self.doc.layers[idx].visible;
                            if eye_button(ui, vis)
                                .on_hover_text(if vis { "Masquer" } else { "Afficher" })
                                .clicked()
                            {
                                self.doc.layers[idx].visible = !vis;
                                self.doc.layers_changed();
                            }
                            // little thumbnail of the layer content
                            let (trect, _) = ui.allocate_exact_size(Vec2::new(30.0, 30.0), Sense::hover());
                            draw_thumb(ui.painter(), trect, &self.doc, idx);
                            if self.renaming == Some(idx) {
                                let r = ui.text_edit_singleline(&mut self.doc.layers[idx].name);
                                if r.lost_focus() {
                                    self.renaming = None;
                                } else {
                                    r.request_focus();
                                }
                            } else {
                                let l = ui.add(
                                    egui::Label::new(
                                        RichText::new(&self.doc.layers[idx].name).color(if vis {
                                            Color32::WHITE
                                        } else {
                                            TEXT_DIM
                                        }),
                                    )
                                    .sense(Sense::click()),
                                );
                                if l.double_clicked() {
                                    self.renaming = Some(idx);
                                } else if l.clicked() {
                                    self.doc.end_stroke();
                                    self.doc.active = idx;
                                }
                                l.on_hover_text("Double-clic pour renommer");
                            }
                        });
                    })
                    .response;
                if resp.interact(Sense::click()).clicked() {
                    self.doc.end_stroke();
                    self.doc.active = idx;
                }
                ui.add_space(3.0);
            }
        });
    }

    fn canvas_area(&mut self, ui: &mut egui::Ui) {
        let (view, resp) = ui.allocate_exact_size(ui.available_size(), Sense::click_and_drag());
        let ctx = ui.ctx().clone();
        self.apply_zoom(&ctx, view);
        self.sync_texture(&ctx);

        // Image précédente à 50 % (calcul seulement quand elle change ; jamais pendant la lecture).
        if self.onion && !self.playing && self.doc.onion_dirty {
            let (w, h) = (self.doc.w, self.doc.h);
            self.onion_tex = self.doc.onion_rgba().map(|px| {
                ctx.load_texture("onion", ColorImage::from_rgba_unmultiplied([w, h], &px), texture_opts())
            });
        }

        let painter = ui.painter_at(view);
        painter.rect_filled(view, 0, BG_CANVAS);

        let page_size = Vec2::new(self.doc.w as f32, self.doc.h as f32) * self.zoom;
        let page = Rect::from_center_size(view.center() + self.pan, page_size);

        // shadow + page
        for i in 1..=6 {
            let e = i as f32 * 1.5;
            painter.rect_filled(
                page.translate(Vec2::new(2.0, 4.0)).expand(e),
                (e as u8).max(2),
                Color32::from_black_alpha(14),
            );
        }
        if let Some(t) = &self.texture {
            painter.image(t.id(), page, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);
        }
        if self.onion && !self.playing && self.doc.current_frame() > 0 {
            if let Some(t) = &self.onion_tex {
                painter.image(t.id(), page, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);
            }
        }

        // Temps écoulé : le dessin clignote (voile rouge doux + cadre) jusqu'à la remise à zéro.
        if self.flash_phase(ctx.input(|i| i.time)) == Some(true) {
            painter.rect_filled(page, 0, ALERT.gamma_multiply(0.30));
            painter.rect_stroke(view.shrink(3.0), 0, Stroke::new(6.0, ALERT), StrokeKind::Inside);
        }

        // ---------------------------------------------------------- input
        let (pointer, primary_pressed, primary_down, events) =
            ctx.input(|i| {
                (
                    i.pointer.hover_pos(),
                    i.pointer.primary_pressed(),
                    i.pointer.primary_down(),
                    i.events.clone(),
                )
            });
        let hovered = resp.hovered();

        // Zoom non réglable (ni molette, ni pincement, ni touches) et page fixe :
        // aucun déplacement (ni clic droit, ni clic milieu, ni Espace).

        let to_img = |p: Pos2, page: Rect, zoom: f32| -> (f32, f32) {
            ((p.x - page.left()) / zoom, (p.y - page.top()) / zoom)
        };

        // paint
        if primary_pressed && hovered && self.playing {
            // Un clic sur la page arrête la lecture (sans dessiner).
            self.playing = false;
        } else if primary_pressed && hovered {
            if let Some(p) = ctx.input(|i| i.pointer.press_origin()) {
                let (x, y) = to_img(p, page, self.zoom);
                if !self.doc.layers[self.doc.active].visible {
                    self.set_status(&ctx, "Le calque actif est masqué : affichez-le pour dessiner dessus.");
                }
                self.doc.begin_stroke(x, y, self.settings());
            }
        }
        if self.doc.is_stroking() {
            if primary_down {
                let mut moved = false;
                for e in &events {
                    if let egui::Event::PointerMoved(p) = e {
                        let (x, y) = to_img(*p, page, self.zoom);
                        self.doc.continue_stroke(x, y);
                        moved = true;
                    }
                }
                let _ = moved;
            } else {
                self.doc.end_stroke();
            }
            ctx.request_repaint();
        }

        // brush outline under the cursor
        if let Some(p) = pointer {
            if view.contains(p) {
                {
                    let r = (self.size() * 0.5 * self.zoom).max(1.0);
                    painter.circle_stroke(p, r, Stroke::new(2.5, Color32::from_black_alpha(140)));
                    painter.circle_stroke(p, r, Stroke::new(1.0, Color32::WHITE));
                    if r < 6.0 {
                        ctx.set_cursor_icon(egui::CursorIcon::Crosshair);
                    } else {
                        ctx.set_cursor_icon(egui::CursorIcon::None);
                    }
                }
            }
        }
    }

    fn status_bar(&mut self, ui: &mut egui::Ui) {
        let now = ui.input(|i| i.time);
        ui.horizontal_centered(|ui| {
            let fmt = match self.doc.orientation {
                Orientation::Portrait => "A4 portrait",
                Orientation::Paysage => "A4 paysage",
            };
            ui.label(RichText::new(format!("Page {fmt} — {} × {} px", self.doc.w, self.doc.h)).color(TEXT_DIM));
            ui.separator();
            ui.label(RichText::new(format!("Zoom {:.0} %", self.zoom * 100.0)).color(TEXT_DIM));
            ui.separator();
            ui.label(
                RichText::new(format!("Image {} / {}", self.doc.current_frame() + 1, self.doc.frame_count()))
                    .color(TEXT_DIM),
            );
            ui.separator();
            ui.label(
                RichText::new(format!("Calque : {}", self.doc.layers[self.doc.active].name)).color(TEXT_DIM),
            );
            ui.separator();
            ui.label(
                RichText::new(format!("{} — {:.0} px", self.brush.name(), self.size())).color(TEXT_DIM),
            );
            if let Some((msg, until)) = &self.status {
                if now < *until {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.label(RichText::new(msg).color(Color32::from_rgb(0xff, 0xd5, 0x4f)));
                    });
                    ui.ctx().request_repaint_after(std::time::Duration::from_millis(500));
                }
            }
        });
    }

    fn shortcuts(&mut self, ctx: &egui::Context, _view: Rect) {
        if ctx.egui_wants_keyboard_input() {
            return;
        }
        // Flèches gauche / droite : image précédente / suivante de l'animation.
        let (prev, next) = ctx.input(|i| (i.key_pressed(Key::ArrowLeft), i.key_pressed(Key::ArrowRight)));
        if self.confirm.is_none() && !self.playing {
            let cur = self.doc.current_frame();
            if prev && cur > 0 {
                self.goto_frame(cur - 1);
            } else if next && cur + 1 < self.doc.frame_count() {
                self.goto_frame(cur + 1);
            }
        }
        let (undo, redo, print, bigger, smaller, full, esc) = ctx.input_mut(|i| {
            let cmd = egui::Modifiers::COMMAND;
            // Ctrl + Z is deliberately ignored: only the Z key alone goes back.
            let _ = i.consume_key(cmd, Key::Z);
            let redo = i.consume_key(cmd, Key::Y);
            (
                i.consume_key(egui::Modifiers::NONE, Key::Z),
                redo,
                i.consume_key(cmd, Key::P),
                i.key_pressed(Key::CloseBracket),
                i.key_pressed(Key::OpenBracket),
                i.consume_key(egui::Modifiers::NONE, Key::F11),
                i.key_pressed(Key::Escape),
            )
        });
        // Navigateur : F11 est déjà géré par le navigateur lui-même.
        #[cfg(target_arch = "wasm32")]
        let full = {
            let _ = full;
            false
        };
        if full {
            self.toggle_fullscreen(ctx);
        }
        if esc && is_fullscreen(ctx) {
            set_fullscreen(ctx, false);
        }
        if undo {
            self.doc.undo();
        }
        if redo {
            self.doc.redo();
        }
        // [ and ] step through the three sizes
        let cur = self.size();
        if bigger {
            if let Some(v) = SIZE_PRESETS.iter().find(|v| **v > cur + 0.5) {
                *self.size_mut() = *v;
            }
        }
        if smaller {
            if let Some(v) = SIZE_PRESETS.iter().rev().find(|v| **v < cur - 0.5) {
                *self.size_mut() = *v;
            }
        }
        if print {
            self.do_print(ctx);
        }
    }

    fn handle_screenshot(&mut self, ctx: &egui::Context) {
        let Some(path) = self.screenshot_path.clone() else { return };
        self.frame_count += 1;
        ctx.request_repaint();
        if self.frame_count >= 120 && !self.shot_requested {
            self.shot_requested = true;
            let slot = self.shot.clone();
            ctx.request_screenshot(move |img| {
                *slot.lock().unwrap() = Some(img);
            });
        }
        let img = self.shot.lock().unwrap().take();
        if let Some(img) = img {
            let [w, h] = img.resolution();
            let mut buf = Vec::with_capacity(w * h * 4);
            for p in img.pixels() {
                buf.extend_from_slice(&p.to_srgba_unmultiplied());
            }
            if let Some(dir) = path.parent() {
                if !dir.as_os_str().is_empty() {
                    let _ = std::fs::create_dir_all(dir);
                }
            }
            if let Err(e) = image::save_buffer(&path, &buf, w as u32, h as u32, image::ExtendedColorType::Rgba8) {
                eprintln!("screenshot failed: {e}");
            }
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }
}

impl eframe::App for AtelierApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        let view_guess = ctx.content_rect();
        self.shortcuts(&ctx, view_guess);
        self.timer_tick(&ctx);
        self.play_tick(&ctx);

        let panel_frame = egui::Frame::new().fill(BG_PANEL).inner_margin(Margin::symmetric(12, 10));

        egui::Panel::top("toolbar")
            .frame(egui::Frame::new().fill(BG_DARK).inner_margin(Margin::symmetric(12, 6)))
            .exact_size(44.0)
            .show(ui, |ui| self.toolbar(ui, view_guess));

        egui::Panel::bottom("status")
            .frame(egui::Frame::new().fill(BG_DARK).inner_margin(Margin::symmetric(12, 3)))
            .exact_size(26.0)
            .show(ui, |ui| self.status_bar(ui));

        egui::Panel::bottom("frames")
            .frame(egui::Frame::new().fill(BG_PANEL).inner_margin(Margin::symmetric(12, 4)))
            .exact_size(40.0)
            .show(ui, |ui| self.frames_bar(ui));

        egui::Panel::left("colors")
            .frame(panel_frame)
            .resizable(false)
            .exact_size(210.0)
            .show(ui, |ui| self.colors_panel(ui));

        egui::Panel::right("brushes_layers")
            .frame(panel_frame)
            .resizable(false)
            .exact_size(250.0)
            .show(ui, |ui| {
                self.brushes_panel(ui);
                ui.add_space(14.0);
                self.layers_panel(ui);
                ui.add_space(10.0);
                self.timer_panel(ui);
            });

        egui::CentralPanel::no_frame().show(ui, |ui| self.canvas_area(ui));

        self.confirm_dialog(&ctx);

        self.handle_screenshot(&ctx);
    }
}

// ---------------------------------------------------------------------- helpers

/// Small square button with a painted up/down triangle.
fn arrow_button(ui: &mut egui::Ui, up: bool, enabled: bool) -> egui::Response {
    let resp = ui.add_enabled(enabled, egui::Button::new("").min_size(Vec2::new(28.0, 22.0)));
    let c = resp.rect.center();
    let col = if enabled { Color32::from_gray(230) } else { Color32::from_gray(110) };
    let (a, b, t) = if up {
        (Pos2::new(c.x - 5.0, c.y + 3.0), Pos2::new(c.x + 5.0, c.y + 3.0), Pos2::new(c.x, c.y - 4.0))
    } else {
        (Pos2::new(c.x - 5.0, c.y - 3.0), Pos2::new(c.x + 5.0, c.y - 3.0), Pos2::new(c.x, c.y + 4.0))
    };
    ui.painter().add(egui::Shape::convex_polygon(vec![a, b, t], col, Stroke::NONE));
    resp
}

/// Painted eye (visible) or closed eye (hidden).
fn eye_button(ui: &mut egui::Ui, open: bool) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(22.0, 22.0), Sense::click());
    let p = ui.painter();
    if resp.hovered() {
        p.rect_filled(rect, 4, Color32::from_white_alpha(20));
    }
    let c = rect.center();
    let col = if open { Color32::from_gray(235) } else { Color32::from_gray(120) };
    let n = 16;
    let upper: Vec<Pos2> = (0..=n)
        .map(|i| {
            let t = i as f32 / n as f32;
            Pos2::new(c.x - 8.0 + 16.0 * t, c.y - (t * std::f32::consts::PI).sin() * 5.0)
        })
        .collect();
    let lower: Vec<Pos2> = (0..=n)
        .map(|i| {
            let t = i as f32 / n as f32;
            Pos2::new(c.x - 8.0 + 16.0 * t, c.y + (t * std::f32::consts::PI).sin() * 5.0)
        })
        .collect();
    if open {
        p.add(egui::Shape::line(upper, Stroke::new(1.4, col)));
        p.add(egui::Shape::line(lower, Stroke::new(1.4, col)));
        p.circle_filled(c, 2.6, col);
    } else {
        p.add(egui::Shape::line(lower, Stroke::new(1.4, col)));
        for k in [-5.0f32, 0.0, 5.0] {
            p.line_segment(
                [Pos2::new(c.x + k, c.y + 4.5), Pos2::new(c.x + k * 1.2, c.y + 7.5)],
                Stroke::new(1.2, col),
            );
        }
    }
    resp
}

fn section_title(ui: &mut egui::Ui, title: &str) {
    ui.label(RichText::new(title.to_uppercase()).size(11.5).strong().color(TEXT_DIM));
    ui.add_space(4.0);
}

fn draw_brush_icon(p: &egui::Painter, rect: Rect, kind: BrushKind, color: Color32) {
    p.rect_filled(rect, 5, Color32::from_gray(245));
    let c = rect.center();
    let col = if kind == BrushKind::Gomme { Color32::from_gray(120) } else { color };
    match kind {
        BrushKind::Stylo => {
            p.circle_filled(c, 5.0, col);
        }
        BrushKind::Gomme => {
            let r = Rect::from_center_size(c, Vec2::new(16.0, 10.0));
            p.rect_filled(r, 2, Color32::from_rgb(0xf4, 0x8f, 0xb1));
            p.rect_filled(Rect::from_min_max(r.min, Pos2::new(r.left() + 6.0, r.bottom())), 2, Color32::from_rgb(0x90, 0xa4, 0xae));
        }
    }
    p.rect_stroke(rect, 5, Stroke::new(1.0, Color32::from_black_alpha(60)), StrokeKind::Inside);
}

/// Small preview of a layer: checkerboard plus a cheap downsample.
fn draw_thumb(p: &egui::Painter, rect: Rect, doc: &Document, idx: usize) {
    p.rect_filled(rect, 3, Color32::from_gray(235));
    let layer = &doc.layers[idx];
    let n = 10usize;
    let cw = rect.width() / n as f32;
    let ch = rect.height() / n as f32;
    let aspect = doc.w as f32 / doc.h as f32;
    let _ = aspect;
    for ty in 0..n {
        for tx in 0..n {
            let sx = (tx * doc.w + doc.w / (2 * n)) / n;
            let sy = (ty * doc.h + doc.h / (2 * n)) / n;
            // sample a few points per cell
            let mut acc = [0u32; 4];
            let mut cnt = 0u32;
            for oy in [0usize, doc.h / (3 * n)] {
                for ox in [0usize, doc.w / (3 * n)] {
                    let x = (sx + ox).min(doc.w - 1);
                    let y = (sy + oy).min(doc.h - 1);
                    let px = layer.pixels[y * doc.w + x];
                    for k in 0..4 {
                        acc[k] += px[k] as u32;
                    }
                    cnt += 1;
                }
            }
            let a = acc[3] / cnt;
            if a > 8 {
                let c = Color32::from_rgba_unmultiplied(
                    (acc[0] / cnt) as u8,
                    (acc[1] / cnt) as u8,
                    (acc[2] / cnt) as u8,
                    a as u8,
                );
                p.rect_filled(
                    Rect::from_min_size(
                        Pos2::new(rect.left() + tx as f32 * cw, rect.top() + ty as f32 * ch),
                        Vec2::new(cw + 0.5, ch + 0.5),
                    ),
                    0,
                    c,
                );
            }
        }
    }
    p.rect_stroke(rect, 3, Stroke::new(1.0, Color32::from_black_alpha(100)), StrokeKind::Inside);
}

fn texture_opts() -> TextureOptions {
    TextureOptions {
        magnification: egui::TextureFilter::Nearest,
        minification: egui::TextureFilter::Linear,
        wrap_mode: egui::TextureWrapMode::ClampToEdge,
        mipmap_mode: Some(egui::TextureFilter::Linear),
    }
}

fn setup_style(ctx: &egui::Context) {
    let mut visuals = egui::Visuals::dark();
    visuals.panel_fill = BG_PANEL;
    visuals.window_fill = BG_PANEL;
    visuals.extreme_bg_color = BG_DARK;
    visuals.selection.bg_fill = ACCENT;
    visuals.selection.stroke = Stroke::new(1.0, Color32::WHITE);
    visuals.widgets.inactive.corner_radius = CornerRadius::same(5);
    visuals.widgets.hovered.corner_radius = CornerRadius::same(5);
    visuals.widgets.active.corner_radius = CornerRadius::same(5);
    visuals.widgets.inactive.weak_bg_fill = Color32::from_rgb(0x40, 0x43, 0x48);
    visuals.widgets.hovered.weak_bg_fill = Color32::from_rgb(0x4c, 0x50, 0x56);
    ctx.set_theme(egui::Theme::Dark);
    ctx.set_visuals_of(egui::Theme::Dark, visuals);
    ctx.all_styles_mut(|style| {
        style.spacing.item_spacing = Vec2::new(8.0, 6.0);
        style.spacing.button_padding = Vec2::new(8.0, 4.0);
        for (ts, font) in style.text_styles.iter_mut() {
            font.size = match ts {
                egui::TextStyle::Small => 11.0,
                egui::TextStyle::Heading => 19.0,
                _ => 14.0,
            };
        }
    });
}

/// Plein écran : fenêtre du système sur PC, API plein écran du navigateur sur le web.
fn is_fullscreen(ctx: &egui::Context) -> bool {
    #[cfg(target_arch = "wasm32")]
    {
        let _ = ctx;
        web_sys::window()
            .and_then(|w| w.document())
            .map(|d| d.fullscreen_element().is_some())
            .unwrap_or(false)
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        ctx.input(|i| i.viewport().fullscreen.unwrap_or(false))
    }
}

fn set_fullscreen(ctx: &egui::Context, on: bool) {
    #[cfg(target_arch = "wasm32")]
    {
        let _ = ctx;
        if let Some(doc) = web_sys::window().and_then(|w| w.document()) {
            if on {
                if let Some(el) = doc.document_element() {
                    let _ = el.request_fullscreen();
                }
            } else {
                doc.exit_fullscreen();
            }
        }
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(on));
    }
}

fn window_handle(cc: &eframe::CreationContext<'_>) -> isize {
    #[cfg(windows)]
    {
        use raw_window_handle::{HasWindowHandle, RawWindowHandle};
        if let Ok(h) = cc.window_handle() {
            if let RawWindowHandle::Win32(w) = h.as_raw() {
                return w.hwnd.get();
            }
        }
    }
    let _ = cc;
    0
}
