//! The wizard window (eframe/egui): night-blue gradient, glowing cards, painted icons, three actions,
//! progress bar and log. Everything is drawn with egui's painter, so no image or font files are needed.

use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver};
use std::thread;

use eframe::egui::{
    self, pos2, vec2, Align, Align2, Color32, CornerRadius, CursorIcon, FontId, Frame, IconData,
    LayerId, Layout, Margin, Mesh, Painter, Pos2, ProgressBar, Rect, RichText, Sense, Shape,
    Stroke, StrokeKind, Ui, Vec2, WidgetInfo, WidgetType,
};

use eframe::epaint::RectShape;

use crate::i18n::{Lang, LANGS};
use crate::install::{self, Options};
use crate::{win, PAYLOAD};

const BG_TOP: Color32 = Color32::from_rgb(0x0D, 0x11, 0x17);
const BG_BOTTOM: Color32 = Color32::from_rgb(0x13, 0x1A, 0x24);
const CARD: Color32 = Color32::from_rgb(0x14, 0x1C, 0x28);
const BORDER: Color32 = Color32::from_rgb(0x26, 0x32, 0x44);
const BORDER_HOT: Color32 = Color32::from_rgb(0x4C, 0x3A, 0x8A);
const ACCENT: Color32 = Color32::from_rgb(0x7C, 0x3A, 0xED);
const ACCENT_HOT: Color32 = Color32::from_rgb(0x8B, 0x5C, 0xF6);
const TEXT: Color32 = Color32::from_rgb(0xD6, 0xE2, 0xF0);
const MUTED: Color32 = Color32::from_rgb(0x8A, 0x98, 0xAB);
const GOOD: Color32 = Color32::from_rgb(0x3D, 0xDC, 0x84);
const WARN: Color32 = Color32::from_rgb(0xF2, 0xB1, 0x3F);
const BAD: Color32 = Color32::from_rgb(0xFF, 0x5A, 0x64);
const INPUT_BG: Color32 = Color32::from_rgb(0x0B, 0x10, 0x16);
const INPUT_BORDER: Color32 = Color32::from_rgb(0x3A, 0x4B, 0x66);

/// Height of the custom title bar that replaces the native one.
const TITLE_H: f32 = 32.0;
/// The content area keeps its old size: the title bar is added on top of it.
const WINDOW: [f32; 2] = [540.0, 640.0 + TITLE_H];
const REPO: &str = "https://github.com/RuSteamDev/RuSteam";

#[derive(Clone, Copy)]
enum Action {
    Install,
    Repair,
    Uninstall,
}

enum Msg {
    Progress(f32, String),
    Finished(Result<(), String>),
}

enum Status {
    Idle,
    Running,
    Done,
    Failed(String),
}

struct App {
    lang: Lang,
    uninstall_only: bool,
    installed: Option<win::Installed>,
    dir: String,
    steam: Option<PathBuf>,
    steam_custom: bool,
    autostart: bool,
    desktop: bool,
    launch: bool,
    wipe: bool,
    status: Status,
    progress: f32,
    log: Vec<String>,
    rx: Option<Receiver<Msg>>,
    logo: Option<egui::TextureHandle>,
}

pub fn run(uninstall_only: bool) -> Result<(), String> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size(WINDOW)
            .with_decorations(false)
            .with_resizable(false)
            .with_maximize_button(false)
            .with_icon(app_icon())
            .with_title("RuSteam Setup"),
        ..Default::default()
    };
    eframe::run_native(
        "RuSteam Setup",
        options,
        Box::new(move |cc| {
            style(&cc.egui_ctx);
            Ok(Box::new(App::new(uninstall_only, &cc.egui_ctx)))
        }),
    )
    .map_err(|e| format!("could not open the setup window: {e}"))
}

fn alpha(c: Color32, a: u8) -> Color32 {
    Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), a)
}

fn style(ctx: &egui::Context) {
    let mut v = egui::Visuals::dark();
    v.panel_fill = Color32::TRANSPARENT;
    v.window_fill = CARD;
    v.window_stroke = Stroke::new(1.0_f32, BORDER);
    v.selection.bg_fill = alpha(ACCENT, 90);
    v.selection.stroke = Stroke::new(1.0_f32, ACCENT);
    v.hyperlink_color = ACCENT;
    v.extreme_bg_color = Color32::from_rgb(0x0B, 0x10, 0x16);
    let radius = CornerRadius::same(7);
    v.widgets.inactive.bg_fill = Color32::from_rgb(0x1B, 0x26, 0x36);
    v.widgets.inactive.weak_bg_fill = Color32::from_rgb(0x1B, 0x26, 0x36);
    v.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, BORDER);
    v.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, ACCENT);
    v.widgets.active.bg_stroke = Stroke::new(1.0_f32, ACCENT_HOT);
    for w in [
        &mut v.widgets.inactive,
        &mut v.widgets.hovered,
        &mut v.widgets.active,
    ] {
        w.corner_radius = radius;
    }
    ctx.set_visuals(v);
    ctx.style_mut(|s| s.spacing.item_spacing = vec2(8.0, 8.0));
}

/// Dark fill and clearly visible borders for a text field or drop-down. Applied to a scoped `Ui`
/// (and to the drop-down's popup), so the global style stays untouched.
fn dark_input_style(s: &mut egui::Style) {
    let v = &mut s.visuals;
    v.extreme_bg_color = INPUT_BG;
    v.window_fill = INPUT_BG;
    v.window_stroke = Stroke::new(1.0_f32, INPUT_BORDER);
    v.widgets.inactive.bg_fill = INPUT_BG;
    v.widgets.inactive.weak_bg_fill = INPUT_BG;
    v.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, INPUT_BORDER);
    v.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, TEXT);
    v.widgets.hovered.bg_fill = INPUT_BG;
    v.widgets.hovered.weak_bg_fill = Color32::from_rgb(0x14, 0x1C, 0x28);
    v.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, Color32::WHITE);
    v.widgets.open.bg_fill = INPUT_BG;
    v.widgets.open.weak_bg_fill = INPUT_BG;
    v.widgets.open.bg_stroke = Stroke::new(1.0_f32, ACCENT);
    v.widgets.open.fg_stroke = Stroke::new(1.0_f32, Color32::WHITE);
}

#[derive(Clone, Copy, PartialEq)]
enum Caption {
    Minimize,
    Close,
}

/// A title bar button; returns whether it was clicked.
fn caption_button(ui: &mut Ui, kind: Caption, label: &str) -> bool {
    let (rect, response) = ui.allocate_exact_size(vec2(46.0, TITLE_H), Sense::click());
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, label));
    let hot = response.hovered();
    let close = kind == Caption::Close;
    if hot {
        let fill = if close {
            BAD
        } else {
            alpha(Color32::WHITE, 20)
        };
        ui.painter().rect_filled(rect, CornerRadius::ZERO, fill);
    }
    let color = if hot && close { Color32::WHITE } else { TEXT };
    let c = rect.center();
    match kind {
        Caption::Minimize => {
            let line = [c + vec2(-5.0, 0.0), c + vec2(5.0, 0.0)];
            ui.painter().line_segment(line, Stroke::new(1.2_f32, color));
        }
        Caption::Close => paint_icon(ui.painter(), Icon::Cross, c, 16.0, color),
    }
    response.clicked()
}

/// The RuSteam emblem (`assets/icon.png`), used for the window icon and the header.
const ICON_PNG: &[u8] = include_bytes!("../../../assets/icon.png");

fn app_icon() -> IconData {
    eframe::icon_data::from_png_bytes(ICON_PNG).unwrap_or_default()
}
#[derive(Clone, Copy)]
enum Icon {
    Play,
    Repair,
    Cross,
    Folder,
    Check,
}

fn paint_icon(p: &Painter, icon: Icon, c: Pos2, s: f32, color: Color32) {
    let stroke = Stroke::new(s * 0.13, color);
    match icon {
        Icon::Play => {
            p.add(Shape::convex_polygon(
                vec![
                    pos2(c.x - s * 0.28, c.y - s * 0.4),
                    pos2(c.x - s * 0.28, c.y + s * 0.4),
                    pos2(c.x + s * 0.4, c.y),
                ],
                color,
                Stroke::NONE,
            ));
        }
        Icon::Cross => {
            let d = s * 0.3;
            p.line_segment([c + vec2(-d, -d), c + vec2(d, d)], stroke);
            p.line_segment([c + vec2(-d, d), c + vec2(d, -d)], stroke);
        }
        Icon::Check => {
            p.add(Shape::line(
                vec![
                    c + vec2(-0.3 * s, 0.02 * s),
                    c + vec2(-0.08 * s, 0.25 * s),
                    c + vec2(0.32 * s, -0.25 * s),
                ],
                stroke,
            ));
        }
        Icon::Repair => {
            let (r, from, to) = (s * 0.34, -1.0_f32, 3.6_f32);
            let at = |a: f32| c + vec2(a.cos(), a.sin()) * r;
            let points = (0..=16)
                .map(|i| at(from + (to - from) * i as f32 / 16.0))
                .collect();
            p.add(Shape::line(points, stroke));
            let end = at(to);
            let normal = vec2(to.cos(), to.sin());
            let tangent = vec2(-to.sin(), to.cos());
            p.add(Shape::convex_polygon(
                vec![
                    end + tangent * (s * 0.26),
                    end + normal * (s * 0.2),
                    end - normal * (s * 0.2),
                ],
                color,
                Stroke::NONE,
            ));
        }
        Icon::Folder => {
            let body = Rect::from_center_size(c + vec2(0.0, s * 0.06), vec2(s * 0.84, s * 0.58));
            let tab = Rect::from_min_size(
                body.left_top() - vec2(0.0, s * 0.12),
                vec2(s * 0.34, s * 0.16),
            );
            p.rect_filled(tab, CornerRadius::same(1), color);
            p.rect_filled(body, CornerRadius::same(2), color);
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Primary,
    Ghost,
    Danger,
}

/// A painted button; returns whether it was clicked. Disabled when the enclosing `Ui` is disabled.
fn fancy_button(ui: &mut Ui, kind: Kind, icon: Icon, label: &str, size: Vec2) -> bool {
    let enabled = ui.is_enabled();
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, enabled, label));
    let hot = enabled && response.hovered();
    let (fill, stroke, text) = match (kind, hot) {
        (Kind::Primary, false) => (ACCENT, ACCENT, Color32::WHITE),
        (Kind::Primary, true) => (ACCENT_HOT, ACCENT_HOT, Color32::WHITE),
        (Kind::Ghost, false) => (
            alpha(Color32::WHITE, 12),
            Color32::from_rgb(0x34, 0x46, 0x5F),
            TEXT,
        ),
        (Kind::Ghost, true) => (alpha(Color32::WHITE, 24), ACCENT, Color32::WHITE),
        (Kind::Danger, false) => (
            Color32::TRANSPARENT,
            Color32::from_rgb(0x4A, 0x2B, 0x33),
            Color32::from_rgb(0xC9, 0x86, 0x8E),
        ),
        (Kind::Danger, true) => (alpha(BAD, 34), BAD, Color32::from_rgb(0xFF, 0x8A, 0x92)),
    };
    let fade = |c: Color32| if enabled { c } else { c.gamma_multiply(0.4) };
    let painter = ui.painter();
    let round = CornerRadius::same(8);
    if hot && kind == Kind::Primary {
        painter.rect_stroke(
            rect.expand(2.0),
            CornerRadius::same(10),
            Stroke::new(2.0_f32, alpha(ACCENT_HOT, 80)),
            StrokeKind::Outside,
        );
    }
    painter.rect(
        rect,
        round,
        fade(fill),
        Stroke::new(1.0_f32, fade(stroke)),
        StrokeKind::Inside,
    );
    let galley = painter.layout_no_wrap(label.to_string(), FontId::proportional(15.0), fade(text));
    let total = 16.0 + 8.0 + galley.size().x;
    let left = rect.center().x - total / 2.0;
    paint_icon(
        painter,
        icon,
        pos2(left + 8.0, rect.center().y),
        16.0,
        fade(text),
    );
    painter.galley(
        pos2(left + 24.0, rect.center().y - galley.size().y / 2.0),
        galley,
        fade(text),
    );
    if enabled {
        response.on_hover_cursor(CursorIcon::PointingHand).clicked()
    } else {
        false
    }
}

/// A full-width clickable row with a blue check box.
fn option_row(ui: &mut Ui, checked: &mut bool, label: &str) {
    let enabled = ui.is_enabled();
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 28.0), Sense::click());
    if enabled && response.clicked() {
        *checked = !*checked;
    }
    response.widget_info(|| WidgetInfo::selected(WidgetType::Checkbox, enabled, *checked, label));
    let fade = |c: Color32| if enabled { c } else { c.gamma_multiply(0.45) };
    let painter = ui.painter();
    if enabled && response.hovered() {
        painter.rect_filled(rect, CornerRadius::same(6), alpha(Color32::WHITE, 10));
    }
    let boxed = Rect::from_center_size(pos2(rect.left() + 16.0, rect.center().y), vec2(18.0, 18.0));
    if *checked {
        painter.rect_filled(boxed, CornerRadius::same(5), fade(ACCENT));
        paint_icon(
            painter,
            Icon::Check,
            boxed.center(),
            18.0,
            fade(Color32::WHITE),
        );
    } else {
        painter.rect_stroke(
            boxed,
            CornerRadius::same(5),
            Stroke::new(1.5_f32, fade(Color32::from_rgb(0x4A, 0x5C, 0x76))),
            StrokeKind::Inside,
        );
    }
    painter.text(
        pos2(rect.left() + 34.0, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        FontId::proportional(14.0),
        fade(TEXT),
    );
    if enabled {
        response.on_hover_cursor(CursorIcon::PointingHand);
    }
}

/// A rounded pill with a translucent fill and a bright border; `dot` adds a glowing status dot.
fn badge(ui: &mut Ui, text: &str, color: Color32, dot: bool) {
    let galley = ui
        .painter()
        .layout_no_wrap(text.to_string(), FontId::proportional(12.5), color);
    let dot_width = if dot { 16.0 } else { 0.0 };
    let size = vec2(galley.size().x + 20.0 + dot_width, 22.0);
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    let painter = ui.painter();
    painter.rect(
        rect,
        CornerRadius::same(11),
        alpha(color, 40),
        Stroke::new(1.0_f32, alpha(color, 230)),
        StrokeKind::Inside,
    );
    if dot {
        let centre = pos2(rect.left() + 13.0, rect.center().y);
        painter.circle_filled(centre, 6.0, alpha(color, 70));
        painter.circle_filled(centre, 3.2, color);
    }
    painter.galley(
        pos2(
            rect.left() + 10.0 + dot_width,
            rect.center().y - galley.size().y / 2.0,
        ),
        galley,
        color,
    );
}

/// A rounded panel whose border lights up while the pointer is over it.
fn card(ui: &mut Ui, content: impl FnOnce(&mut Ui)) {
    let slot = ui.painter().add(Shape::Noop);
    let inner = Frame::new().inner_margin(Margin::same(12)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        content(ui);
    });
    let rect = inner.response.rect;
    let border = if ui.rect_contains_pointer(rect) {
        BORDER_HOT
    } else {
        BORDER
    };
    ui.painter().set(
        slot,
        Shape::Rect(RectShape::new(
            rect,
            CornerRadius::same(10),
            CARD,
            Stroke::new(1.0_f32, border),
            StrokeKind::Inside,
        )),
    );
}

/// The emblem as a texture for the header, smoothed so it stays crisp when drawn small.
fn load_logo(ctx: &egui::Context) -> Option<egui::TextureHandle> {
    let icon = app_icon();
    let size = [icon.width as usize, icon.height as usize];
    if size[0] == 0 || icon.rgba.len() != size[0] * size[1] * 4 {
        return None;
    }
    let image = egui::ColorImage::from_rgba_unmultiplied(size, &icon.rgba);
    let options = egui::TextureOptions {
        mipmap_mode: Some(egui::TextureFilter::Linear),
        ..egui::TextureOptions::LINEAR
    };
    Some(ctx.load_texture("logo", image, options))
}

fn paint_background(ctx: &egui::Context) {
    let rect = ctx.content_rect();
    let mut mesh = Mesh::default();
    mesh.colored_vertex(rect.left_top(), BG_TOP);
    mesh.colored_vertex(rect.right_top(), BG_TOP);
    mesh.colored_vertex(rect.right_bottom(), BG_BOTTOM);
    mesh.colored_vertex(rect.left_bottom(), BG_BOTTOM);
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(0, 2, 3);
    ctx.layer_painter(LayerId::background())
        .add(Shape::mesh(mesh));
}

impl App {
    fn new(uninstall_only: bool, ctx: &egui::Context) -> Self {
        let installed = win::installed();
        let dir = win::default_dir().display().to_string();
        Self {
            lang: Lang::from_windows(win::ui_language()),
            uninstall_only,
            installed,
            dir,
            steam: win::detect_steam(),
            steam_custom: false,
            autostart: true,
            desktop: false,
            launch: true,
            wipe: false,
            status: Status::Idle,
            progress: 0.0,
            log: Vec::new(),
            rx: None,
            logo: load_logo(ctx),
        }
    }

    fn start(&mut self, ctx: &egui::Context, action: Action) {
        let (tx, rx) = mpsc::channel();
        self.rx = Some(rx);
        self.status = Status::Running;
        self.progress = 0.0;
        self.log.clear();
        let opts = Options {
            dir: PathBuf::from(&self.dir),
            autostart: self.autostart,
            desktop_shortcut: self.desktop,
            steam_path: self.steam_custom.then(|| self.steam.clone()).flatten(),
            launch: self.launch,
        };
        let wipe = self.wipe;
        let ctx = ctx.clone();
        thread::spawn(move || {
            let mut log = |fraction: f32, line: &str| {
                let _ = tx.send(Msg::Progress(fraction, line.to_string()));
                ctx.request_repaint();
            };
            let result = match action {
                Action::Install => install::install(&opts, false, PAYLOAD, &mut log),
                Action::Repair => install::install(&opts, true, PAYLOAD, &mut log),
                Action::Uninstall => install::uninstall(&opts.dir, wipe, PAYLOAD, &mut log),
            };
            let _ = tx.send(Msg::Finished(result.map_err(|e| format!("{e:#}"))));
            ctx.request_repaint();
        });
    }

    fn poll(&mut self) {
        let Some(rx) = &self.rx else { return };
        while let Ok(msg) = rx.try_recv() {
            match msg {
                Msg::Progress(fraction, line) => {
                    self.progress = fraction;
                    self.log.push(line);
                }
                Msg::Finished(Ok(())) => {
                    self.status = Status::Done;
                    self.progress = 1.0;
                    self.installed = win::installed();
                    self.rx = None;
                    return;
                }
                Msg::Finished(Err(e)) => {
                    self.log.push(format!("Error: {e}"));
                    self.status = Status::Failed(e);
                    self.rx = None;
                    return;
                }
            }
        }
    }
}

impl eframe::App for App {
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        BG_TOP.to_normalized_gamma_f32()
    }

    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll();
        paint_background(ctx);
        let t = self.lang.t();
        let running = matches!(self.status, Status::Running);
        let installed = self.installed.is_some();
        let mut action = None;

        egui::TopBottomPanel::top("titlebar")
            .exact_height(TITLE_H)
            .frame(Frame::new())
            .show_separator_line(false)
            .show(ctx, |ui| {
                let bar = ui.max_rect();
                let drag = ui.interact(bar, ui.id().with("drag"), Sense::click_and_drag());
                if drag.drag_started_by(egui::PointerButton::Primary) {
                    ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
                }
                let mut x = bar.left() + 12.0;
                if let Some(logo) = &self.logo {
                    let rect =
                        Rect::from_center_size(pos2(x + 9.0, bar.center().y), vec2(18.0, 18.0));
                    let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
                    ui.painter().image(logo.id(), rect, uv, Color32::WHITE);
                    x += 28.0;
                }
                ui.painter().text(
                    pos2(x, bar.center().y),
                    Align2::LEFT_CENTER,
                    "RuSteam Installer",
                    FontId::proportional(13.0),
                    TEXT,
                );
                let layout = Layout::right_to_left(Align::Center);
                ui.scope_builder(egui::UiBuilder::new().max_rect(bar).layout(layout), |ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    if caption_button(ui, Caption::Close, "Close") {
                        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    }
                    if caption_button(ui, Caption::Minimize, "Minimize") {
                        ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
                    }
                });
            });

        egui::TopBottomPanel::bottom("footer")
            .frame(
                Frame::new()
                    .fill(alpha(Color32::BLACK, 70))
                    .inner_margin(Margin::symmetric(16, 10)),
            )
            .show_separator_line(false)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.hyperlink_to(RichText::new("GitHub").small(), REPO);
                    ui.label(RichText::new("•").color(MUTED).small());
                    ui.label(RichText::new(t.license).color(MUTED).small());
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.add_enabled_ui(!running, |ui| {
                            if fancy_button(
                                ui,
                                Kind::Ghost,
                                Icon::Cross,
                                t.close,
                                vec2(104.0, 30.0),
                            ) {
                                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                            }
                        });
                    });
                });
            });

        egui::CentralPanel::default()
            .frame(Frame::new().inner_margin(Margin::symmetric(16, 14)))
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    let (bar, _) = ui.allocate_exact_size(vec2(4.0, 46.0), Sense::hover());
                    ui.painter().rect_filled(bar, CornerRadius::same(2), ACCENT);
                    if let Some(logo) = &self.logo {
                        ui.image((logo.id(), vec2(48.0, 48.0)));
                    }
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 2.0;
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new("RuSteam")
                                    .size(28.0)
                                    .strong()
                                    .color(Color32::WHITE),
                            );
                            badge(
                                ui,
                                concat!("v", env!("CARGO_PKG_VERSION")),
                                ACCENT_HOT,
                                false,
                            );
                        });
                        ui.label(RichText::new(t.tagline).color(MUTED));
                    });
                    ui.with_layout(Layout::right_to_left(Align::TOP), |ui| {
                        ui.scope(|ui| {
                            dark_input_style(ui.style_mut());
                            egui::ComboBox::from_id_salt("lang")
                                .selected_text(
                                    LANGS
                                        .iter()
                                        .find(|(l, _)| *l == self.lang)
                                        .map_or("", |(_, n)| *n),
                                )
                                .popup_style(egui::style::StyleModifier::from(dark_input_style))
                                .show_ui(ui, |ui| {
                                    for (lang, name) in LANGS {
                                        ui.selectable_value(&mut self.lang, lang, name);
                                    }
                                });
                        });
                    });
                });

                card(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("RuSteam").strong().color(TEXT));
                        match &self.installed {
                            Some(i) => {
                                badge(ui, &format!("{} {}", t.installed, i.version), GOOD, true)
                            }
                            None => badge(ui, t.not_installed, MUTED, true),
                        }
                    });
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Steam").strong().color(TEXT));
                        match &self.steam {
                            Some(_) => badge(ui, t.steam_found, GOOD, true),
                            None => badge(ui, t.steam_missing, WARN, true),
                        }
                        if !self.uninstall_only {
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                ui.add_enabled_ui(!running, |ui| {
                                    if fancy_button(
                                        ui,
                                        Kind::Ghost,
                                        Icon::Folder,
                                        t.browse,
                                        vec2(104.0, 28.0),
                                    ) {
                                        if let Some(path) = rfd::FileDialog::new().pick_folder() {
                                            self.steam = Some(path);
                                            self.steam_custom = true;
                                        }
                                    }
                                });
                            });
                        }
                    });
                    if let Some(steam) = &self.steam {
                        ui.add(
                            egui::Label::new(
                                RichText::new(steam.display().to_string())
                                    .color(MUTED)
                                    .small(),
                            )
                            .truncate(),
                        );
                    }
                });

                // The progress card takes this card's place so everything fits the fixed window.
                if !self.uninstall_only && !matches!(self.status, Status::Running | Status::Done) {
                    card(ui, |ui| {
                        ui.horizontal(|ui| {
                            let (icon_rect, _) =
                                ui.allocate_exact_size(vec2(18.0, 18.0), Sense::hover());
                            paint_icon(
                                ui.painter(),
                                Icon::Folder,
                                icon_rect.center(),
                                16.0,
                                ACCENT,
                            );
                            ui.label(RichText::new(t.location).strong().color(TEXT));
                        });
                        ui.horizontal(|ui| {
                            let editable = !running && !installed;
                            ui.scope(|ui| {
                                dark_input_style(ui.style_mut());
                                ui.add_enabled(
                                    editable,
                                    egui::TextEdit::singleline(&mut self.dir)
                                        .desired_width(ui.available_width() - 120.0),
                                );
                            });
                            ui.add_enabled_ui(editable, |ui| {
                                if fancy_button(
                                    ui,
                                    Kind::Ghost,
                                    Icon::Folder,
                                    t.browse,
                                    vec2(104.0, 28.0),
                                ) {
                                    if let Some(path) = rfd::FileDialog::new().pick_folder() {
                                        self.dir = path.display().to_string();
                                    }
                                }
                            });
                        });
                        ui.add_enabled_ui(!running, |ui| {
                            ui.spacing_mut().item_spacing.y = 2.0;
                            option_row(ui, &mut self.autostart, t.opt_autostart);
                            option_row(ui, &mut self.desktop, t.opt_desktop);
                            option_row(ui, &mut self.launch, t.opt_launch);
                        });
                    });
                }

                card(ui, |ui| {
                    ui.add_enabled_ui(!running, |ui| {
                        let desc = |ui: &mut Ui, text: &str| {
                            ui.add(
                                egui::Label::new(RichText::new(text).color(MUTED).small()).wrap(),
                            );
                        };
                        let big = vec2(128.0, 34.0);
                        if !self.uninstall_only {
                            ui.horizontal(|ui| {
                                let label = if installed { t.update } else { t.install };
                                if fancy_button(ui, Kind::Primary, Icon::Play, label, big) {
                                    action = Some(Action::Install);
                                }
                                desc(ui, t.install_desc);
                            });
                            ui.horizontal(|ui| {
                                ui.add_enabled_ui(installed, |ui| {
                                    if fancy_button(ui, Kind::Ghost, Icon::Repair, t.repair, big) {
                                        action = Some(Action::Repair);
                                    }
                                });
                                desc(ui, t.repair_desc);
                            });
                        }
                        option_row(ui, &mut self.wipe, t.opt_wipe);
                        ui.horizontal(|ui| {
                            ui.add_enabled_ui(installed, |ui| {
                                if fancy_button(ui, Kind::Danger, Icon::Cross, t.uninstall, big) {
                                    action = Some(Action::Uninstall);
                                }
                            });
                            desc(ui, t.uninstall_desc);
                        });
                    });
                });

                match &self.status {
                    Status::Idle => {}
                    Status::Failed(e) => {
                        ui.add(
                            egui::Label::new(
                                RichText::new(format!("●  {}: {e}", t.failed)).color(BAD),
                            )
                            .truncate(),
                        )
                        .on_hover_text(e);
                    }
                    Status::Running | Status::Done => {
                        card(ui, |ui| {
                            if running {
                                ui.label(RichText::new(t.working).color(TEXT));
                            } else {
                                ui.label(
                                    RichText::new(format!("●  {}", t.done)).color(GOOD).strong(),
                                );
                            }
                            ui.add(
                                ProgressBar::new(self.progress)
                                    .fill(ACCENT)
                                    .corner_radius(CornerRadius::same(6))
                                    .animate(running),
                            );
                            egui::CollapsingHeader::new(RichText::new(t.details).color(MUTED))
                                .default_open(true)
                                .show(ui, |ui| {
                                    egui::ScrollArea::vertical()
                                        .max_height(84.0)
                                        .auto_shrink([false, true])
                                        .stick_to_bottom(true)
                                        .show(ui, |ui| {
                                            for line in &self.log {
                                                ui.label(
                                                    RichText::new(line)
                                                        .monospace()
                                                        .small()
                                                        .color(MUTED),
                                                );
                                            }
                                        });
                                });
                        });
                    }
                }
            });

        if let Some(action) = action {
            self.start(ctx, action);
        }
    }
}
