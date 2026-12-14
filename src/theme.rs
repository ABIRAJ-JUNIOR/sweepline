//! Dark, API-client-style theme: charcoal panels, hairline borders and a
//! single warm orange accent for primary actions.

use eframe::egui::{self, Color32, CornerRadius, FontFamily, FontId, Stroke, TextStyle, Theme, Visuals};

pub const BG: Color32 = Color32::from_rgb(0x1b, 0x1b, 0x1b);
pub const PANEL: Color32 = Color32::from_rgb(0x21, 0x21, 0x21);
pub const SURFACE: Color32 = Color32::from_rgb(0x2a, 0x2a, 0x2a);
pub const SURFACE_HOVER: Color32 = Color32::from_rgb(0x33, 0x33, 0x33);
pub const SURFACE_ACTIVE: Color32 = Color32::from_rgb(0x3b, 0x3b, 0x3b);
pub const BORDER: Color32 = Color32::from_rgb(0x34, 0x34, 0x34);
pub const BORDER_STRONG: Color32 = Color32::from_rgb(0x48, 0x48, 0x48);
pub const TEXT: Color32 = Color32::from_rgb(0xe8, 0xe8, 0xe8);
pub const TEXT_DIM: Color32 = Color32::from_rgb(0x9a, 0x9a, 0x9a);
pub const TEXT_FAINT: Color32 = Color32::from_rgb(0x6e, 0x6e, 0x6e);
pub const ACCENT: Color32 = Color32::from_rgb(0xff, 0x6c, 0x37);
pub const SUCCESS: Color32 = Color32::from_rgb(0x4c, 0xc3, 0x8a);
pub const WARN: Color32 = Color32::from_rgb(0xf2, 0xb2, 0x3b);
pub const DANGER: Color32 = Color32::from_rgb(0xeb, 0x57, 0x57);
pub const INFO: Color32 = Color32::from_rgb(0x5b, 0x9c, 0xf5);

/// Distinct colours for category bars and dots.
pub const PALETTE: [Color32; 10] = [
    Color32::from_rgb(0xff, 0x6c, 0x37),
    Color32::from_rgb(0x5b, 0x9c, 0xf5),
    Color32::from_rgb(0x4c, 0xc3, 0x8a),
    Color32::from_rgb(0xb1, 0x7c, 0xf2),
    Color32::from_rgb(0xf2, 0xb2, 0x3b),
    Color32::from_rgb(0x3c, 0xc8, 0xc8),
    Color32::from_rgb(0xeb, 0x6f, 0x9c),
    Color32::from_rgb(0x9c, 0xc8, 0x4a),
    Color32::from_rgb(0xe0, 0x8a, 0x5a),
    Color32::from_rgb(0x8a, 0x9b, 0xb8),
];

pub fn category_color(i: usize) -> Color32 {
    PALETTE[i % PALETTE.len()]
}

pub fn apply(ctx: &egui::Context) {
    ctx.set_theme(egui::ThemePreference::Dark);
    let mut style = (*ctx.style_of(Theme::Dark)).clone();

    let mut v = Visuals::dark();
    v.panel_fill = BG;
    v.window_fill = PANEL;
    v.extreme_bg_color = Color32::from_rgb(0x16, 0x16, 0x16);
    v.faint_bg_color = Color32::from_rgb(0x23, 0x23, 0x23);
    v.code_bg_color = SURFACE;
    v.window_stroke = Stroke::new(1.0_f32, BORDER_STRONG);
    v.window_corner_radius = CornerRadius::same(8);
    v.menu_corner_radius = CornerRadius::same(6);
    v.hyperlink_color = INFO;
    v.selection.bg_fill = Color32::from_rgba_unmultiplied(0xff, 0x6c, 0x37, 80);
    v.selection.stroke = Stroke::new(1.0_f32, ACCENT);
    v.striped = true;

    let radius = CornerRadius::same(4);
    let w = &mut v.widgets;
    w.noninteractive.bg_fill = PANEL;
    w.noninteractive.weak_bg_fill = PANEL;
    w.noninteractive.bg_stroke = Stroke::new(1.0_f32, BORDER);
    w.noninteractive.fg_stroke = Stroke::new(1.0_f32, TEXT);
    w.noninteractive.corner_radius = radius;

    w.inactive.bg_fill = SURFACE;
    w.inactive.weak_bg_fill = SURFACE;
    w.inactive.bg_stroke = Stroke::new(1.0_f32, BORDER_STRONG);
    w.inactive.fg_stroke = Stroke::new(1.0_f32, TEXT);
    w.inactive.corner_radius = radius;

    w.hovered.bg_fill = SURFACE_HOVER;
    w.hovered.weak_bg_fill = SURFACE_HOVER;
    w.hovered.bg_stroke = Stroke::new(1.0_f32, Color32::from_rgb(0x5a, 0x5a, 0x5a));
    w.hovered.fg_stroke = Stroke::new(1.5_f32, Color32::WHITE);
    w.hovered.corner_radius = radius;
    w.hovered.expansion = 0.0;

    w.active.bg_fill = SURFACE_ACTIVE;
    w.active.weak_bg_fill = SURFACE_ACTIVE;
    w.active.bg_stroke = Stroke::new(1.0_f32, ACCENT);
    w.active.fg_stroke = Stroke::new(1.5_f32, Color32::WHITE);
    w.active.corner_radius = radius;
    w.active.expansion = 0.0;

    w.open = w.active;
    style.visuals = v;

    style.spacing.item_spacing = egui::vec2(8.0, 6.0);
    style.spacing.button_padding = egui::vec2(12.0, 5.0);
    style.spacing.interact_size.y = 26.0;
    style.spacing.scroll.bar_width = 8.0;
    style.text_styles = [
        (TextStyle::Small, FontId::new(11.0, FontFamily::Proportional)),
        (TextStyle::Body, FontId::new(13.5, FontFamily::Proportional)),
        (TextStyle::Button, FontId::new(13.5, FontFamily::Proportional)),
        (TextStyle::Heading, FontId::new(20.0, FontFamily::Proportional)),
        (TextStyle::Monospace, FontId::new(12.5, FontFamily::Monospace)),
    ]
    .into();

    ctx.set_style_of(Theme::Dark, style);
}
