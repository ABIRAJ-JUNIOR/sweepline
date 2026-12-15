//! Small reusable UI pieces.

use eframe::egui::{
    self, Align2, Color32, CornerRadius, FontId, Frame, Margin, Response, RichText, Sense, Stroke, Ui,
};

use crate::theme::*;

pub fn primary_button(ui: &mut Ui, text: &str, enabled: bool) -> Response {
    let fill = if enabled { ACCENT } else { Color32::from_rgb(0x6b, 0x3a, 0x28) };
    ui.add_enabled(
        enabled,
        egui::Button::new(RichText::new(text).color(Color32::WHITE).strong())
            .fill(fill)
            .stroke(Stroke::NONE)
            .corner_radius(CornerRadius::same(4))
            .min_size(egui::vec2(96.0, 34.0)),
    )
}

pub fn danger_button(ui: &mut Ui, text: &str, enabled: bool) -> Response {
    let fill = if enabled { DANGER } else { Color32::from_rgb(0x5a, 0x2c, 0x2c) };
    ui.add_enabled(
        enabled,
        egui::Button::new(RichText::new(text).color(Color32::WHITE).strong())
            .fill(fill)
            .stroke(Stroke::NONE)
            .corner_radius(CornerRadius::same(4))
            .min_size(egui::vec2(96.0, 34.0)),
    )
}

pub fn secondary_button(ui: &mut Ui, text: &str, enabled: bool) -> Response {
    ui.add_enabled(
        enabled,
        egui::Button::new(RichText::new(text).color(TEXT))
            .fill(SURFACE)
            .stroke(Stroke::new(1.0_f32, BORDER_STRONG))
            .corner_radius(CornerRadius::same(4))
            .min_size(egui::vec2(80.0, 34.0)),
    )
}

pub fn small_button(ui: &mut Ui, text: &str) -> Response {
    ui.add(
        egui::Button::new(RichText::new(text).size(12.0).color(TEXT_DIM))
            .fill(Color32::TRANSPARENT)
            .stroke(Stroke::NONE)
            .min_size(egui::vec2(0.0, 22.0)),
    )
}

/// Small rounded label, e.g. "ADMIN".
pub fn badge(ui: &mut Ui, text: &str, color: Color32) -> Response {
    let galley = ui
        .painter()
        .layout_no_wrap(text.to_string(), FontId::proportional(10.0), color);
    let size = galley.size() + egui::vec2(12.0, 6.0);
    let (rect, resp) = ui.allocate_exact_size(size, Sense::hover());
    let painter = ui.painter();
    painter.rect(
        rect,
        CornerRadius::same(3),
        color.gamma_multiply(0.18),
        Stroke::new(1.0_f32, color.gamma_multiply(0.6)),
        egui::StrokeKind::Inside,
    );
    painter.galley(rect.center() - galley.size() / 2.0, galley, color);
    resp
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum WindowButton {
    Minimize,
    Maximize,
    Restore,
    Close,
}

/// Title-bar window control, Windows 11 style: full bar height, 46 px wide,
/// thin line glyphs; close turns red on hover.
pub fn window_button(ui: &mut Ui, kind: WindowButton, height: f32) -> Response {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(46.0, height), Sense::click());
    let painter = ui.painter();
    let hovered = resp.hovered();
    if hovered {
        let fill = if kind == WindowButton::Close {
            Color32::from_rgb(0xc4, 0x2b, 0x1c)
        } else {
            SURFACE_HOVER
        };
        painter.rect_filled(rect, CornerRadius::ZERO, fill);
    }
    let color = if hovered { Color32::WHITE } else { TEXT_DIM };
    let stroke = Stroke::new(1.0_f32, color);
    let c = rect.center();
    let h = 5.0;
    match kind {
        WindowButton::Minimize => {
            painter.line_segment([egui::pos2(c.x - h, c.y), egui::pos2(c.x + h, c.y)], stroke);
        }
        WindowButton::Maximize => {
            painter.rect_stroke(
                egui::Rect::from_center_size(c, egui::vec2(2.0 * h, 2.0 * h)),
                CornerRadius::same(1),
                stroke,
                egui::StrokeKind::Inside,
            );
        }
        WindowButton::Restore => {
            let back = egui::Rect::from_center_size(c + egui::vec2(2.0, -2.0), egui::vec2(8.0, 8.0));
            let front = egui::Rect::from_center_size(c + egui::vec2(-1.0, 1.0), egui::vec2(8.0, 8.0));
            painter.line_segment([back.left_top(), back.right_top()], stroke);
            painter.line_segment([back.right_top(), back.right_bottom()], stroke);
            painter.rect_filled(front, CornerRadius::ZERO, if hovered { SURFACE_HOVER } else { PANEL });
            painter.rect_stroke(front, CornerRadius::same(1), stroke, egui::StrokeKind::Inside);
        }
        WindowButton::Close => {
            painter.line_segment([c + egui::vec2(-h, -h), c + egui::vec2(h, h)], stroke);
            painter.line_segment([c + egui::vec2(-h, h), c + egui::vec2(h, -h)], stroke);
        }
    }
    resp
}

/// Label in a fixed-width slot, left- or right-aligned, truncated if needed.
pub fn fixed_label(ui: &mut Ui, width: f32, text: RichText, right: bool) {
    let layout = if right {
        egui::Layout::right_to_left(egui::Align::Center)
    } else {
        egui::Layout::left_to_right(egui::Align::Center)
    };
    ui.allocate_ui_with_layout(egui::vec2(width, 20.0), layout, |ui| {
        ui.set_width(width);
        ui.add(egui::Label::new(text).truncate());
    });
}

/// Card container used across views.
pub fn card<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    Frame::new()
        .fill(PANEL)
        .stroke(Stroke::new(1.0_f32, BORDER))
        .corner_radius(CornerRadius::same(6))
        .inner_margin(Margin::same(16))
        .show(ui, add)
        .inner
}

pub fn section_title(ui: &mut Ui, title: &str) {
    ui.label(RichText::new(title).size(14.5).strong().color(TEXT));
}

pub fn stat_card(ui: &mut Ui, label: &str, value: &str, sub: &str, accent: Color32) {
    Frame::new()
        .fill(PANEL)
        .stroke(Stroke::new(1.0_f32, BORDER))
        .corner_radius(CornerRadius::same(6))
        .inner_margin(Margin::same(14))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                let (r, _) = ui.allocate_exact_size(egui::vec2(8.0, 8.0), Sense::hover());
                ui.painter().circle_filled(r.center(), 4.0, accent);
                ui.label(RichText::new(label.to_uppercase()).size(11.0).color(TEXT_DIM).strong());
            });
            ui.add_space(4.0);
            ui.label(RichText::new(value).size(26.0).strong().color(TEXT));
            ui.label(RichText::new(sub).size(12.0).color(TEXT_DIM));
        });
}

/// Browser-style tab in the tab strip above the workspace.
pub fn tab(ui: &mut Ui, icon: &str, label: &str, active: bool) -> Response {
    let galley_w = ui.fonts(|f| f.layout_no_wrap(label.to_string(), FontId::proportional(13.0), TEXT).size().x);
    let size = egui::vec2(galley_w + 52.0, ui.available_height());
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    let painter = ui.painter();
    if active {
        painter.rect_filled(rect, CornerRadius::ZERO, BG);
        painter.rect_filled(
            egui::Rect::from_min_size(rect.left_top(), egui::vec2(rect.width(), 2.0)),
            CornerRadius::ZERO,
            ACCENT,
        );
    } else if resp.hovered() {
        painter.rect_filled(rect, CornerRadius::ZERO, SURFACE_HOVER.gamma_multiply(0.5));
    }
    painter.line_segment([rect.right_top(), rect.right_bottom()], Stroke::new(1.0_f32, BORDER));
    let color = if active { TEXT } else { TEXT_DIM };
    painter.text(rect.left_center() + egui::vec2(14.0, 0.0), Align2::LEFT_CENTER, icon, FontId::proportional(13.0), if active { ACCENT } else { TEXT_DIM });
    painter.text(rect.left_center() + egui::vec2(34.0, 0.0), Align2::LEFT_CENTER, label, FontId::proportional(13.0), color);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Coloured call-out box (info / warning / danger).
pub fn callout(ui: &mut Ui, color: Color32, icon: &str, text: &str) {
    Frame::new()
        .fill(color.gamma_multiply(0.12))
        .stroke(Stroke::new(1.0_f32, color.gamma_multiply(0.5)))
        .corner_radius(CornerRadius::same(4))
        .inner_margin(Margin::symmetric(12, 10))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(icon).color(color).size(15.0));
                ui.label(RichText::new(text).color(TEXT).size(13.0));
            });
        });
}

/// Horizontal proportion bar.
pub fn bar(ui: &mut Ui, fraction: f32, color: Color32, width: f32) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, 8.0), Sense::hover());
    let painter = ui.painter();
    painter.rect_filled(rect, CornerRadius::same(4), SURFACE);
    let mut fill = rect;
    fill.set_width((rect.width() * fraction.clamp(0.0, 1.0)).max(if fraction > 0.0 { 3.0 } else { 0.0 }));
    painter.rect_filled(fill, CornerRadius::same(4), color);
}

// ------------------------------------------------------- settings controls

/// Small uppercase label above a group of settings.
pub fn group_label(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text.to_uppercase()).size(11.0).strong().color(TEXT_FAINT));
    ui.add_space(4.0);
}

/// Card that holds settings rows, separated with [`row_divider`].
pub fn group<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    Frame::new()
        .fill(PANEL)
        .stroke(Stroke::new(1.0_f32, BORDER))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::symmetric(18, 4))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui)
        })
        .inner
}

/// Thin line between rows of a settings group.
pub fn row_divider(ui: &mut Ui) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 1.0), Sense::hover());
    ui.painter().rect_filled(rect, CornerRadius::ZERO, BORDER);
}

/// Bold row title.
pub fn row_title(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).size(13.5).strong().color(TEXT));
}

/// Dimmed, wrapping row description.
pub fn row_desc(ui: &mut Ui, text: &str) {
    ui.add(egui::Label::new(RichText::new(text).size(12.0).color(TEXT_DIM)).wrap());
}

/// A settings row: free-form content on the left, a control on the right
/// (given a fixed `control_width`), vertically centred.
pub fn setting_row_with(
    ui: &mut Ui,
    control_width: f32,
    left: impl FnOnce(&mut Ui),
    control: impl FnOnce(&mut Ui),
) {
    ui.add_space(14.0);
    let left_width = (ui.available_width() - control_width - 20.0).max(140.0);
    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            ui.set_width(left_width);
            ui.spacing_mut().item_spacing.y = 3.0;
            left(ui);
        });
        ui.add_space(20.0);
        ui.allocate_ui_with_layout(
            egui::vec2(ui.available_width(), 30.0),
            egui::Layout::right_to_left(egui::Align::Center),
            control,
        );
    });
    ui.add_space(14.0);
}

/// A settings row with a title and a description on the left.
pub fn setting_row(ui: &mut Ui, title: &str, desc: &str, control_width: f32, control: impl FnOnce(&mut Ui)) {
    setting_row_with(
        ui,
        control_width,
        |ui| {
            row_title(ui, title);
            if !desc.is_empty() {
                row_desc(ui, desc);
            }
        },
        control,
    );
}

/// On/off switch. Returns the response; `changed()` is set when flipped.
pub fn toggle(ui: &mut Ui, on: &mut bool) -> Response {
    let (rect, mut resp) = ui.allocate_exact_size(egui::vec2(38.0, 22.0), Sense::click());
    if resp.clicked() {
        *on = !*on;
        resp.mark_changed();
    }
    resp.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::Checkbox, ui.is_enabled(), *on, ""));
    let t = ui.ctx().animate_bool(resp.id, *on);
    let off = SURFACE_ACTIVE;
    let mix = |a: u8, b: u8| (a as f32 + (b as f32 - a as f32) * t).round() as u8;
    let fill = Color32::from_rgb(mix(off.r(), ACCENT.r()), mix(off.g(), ACCENT.g()), mix(off.b(), ACCENT.b()));
    let painter = ui.painter();
    let stroke = if *on { Stroke::NONE } else { Stroke::new(1.0_f32, BORDER_STRONG) };
    painter.rect(rect, CornerRadius::same(11), fill, stroke, egui::StrokeKind::Inside);
    let x = egui::lerp((rect.left() + 11.0)..=(rect.right() - 11.0), t);
    painter.circle_filled(egui::pos2(x, rect.center().y), 8.0, Color32::WHITE);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Segmented control: one of several options, like a set of joined tabs.
/// Returns true when the value changed.
pub fn segmented<T: PartialEq + Copy>(ui: &mut Ui, value: &mut T, options: &[(T, &str)], enabled: bool) -> bool {
    let mut changed = false;
    Frame::new()
        .fill(BG)
        .stroke(Stroke::new(1.0_f32, BORDER))
        .corner_radius(CornerRadius::same(6))
        .inner_margin(Margin::same(3))
        .show(ui, |ui| {
            // Always left to right, also inside a right-aligned row.
            ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 2.0;
                for (option, label) in options {
                    let selected = *value == *option;
                    let text = RichText::new(*label).size(12.5).color(if selected { TEXT } else { TEXT_DIM });
                    let button = egui::Button::new(if selected { text.strong() } else { text })
                        .fill(if selected { SURFACE_ACTIVE } else { Color32::TRANSPARENT })
                        .stroke(Stroke::NONE)
                        .corner_radius(CornerRadius::same(4))
                        .min_size(egui::vec2(0.0, 26.0));
                    if ui.add_enabled(enabled, button).clicked() && !selected {
                        *value = *option;
                        changed = true;
                    }
                }
            });
        });
    changed
}

/// Small coloured dot, e.g. before a status line.
pub fn status_dot(ui: &mut Ui, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(8.0, 14.0), Sense::hover());
    ui.painter().circle_filled(rect.center(), 3.5, color);
}

/// Text-only link-style button in the accent colour.
pub fn link_button(ui: &mut Ui, text: &str) -> Response {
    ui.add(egui::Label::new(RichText::new(text).size(12.5).color(ACCENT)).sense(Sense::click()))
        .on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Small line icons, drawn instead of emoji (which the UI font renders poorly
/// at small sizes).
#[derive(Clone, Copy)]
pub enum Icon {
    Folder,
    Lock,
    Shield,
}

pub fn icon(ui: &mut Ui, kind: Icon, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(14.0, 14.0), Sense::hover());
    let p = |x: f32, y: f32| rect.min + egui::vec2(x, y);
    let stroke = Stroke::new(1.2_f32, color);
    let painter = ui.painter();
    let closed = |pts: Vec<egui::Pos2>| egui::Shape::closed_line(pts, stroke);
    match kind {
        Icon::Folder => {
            painter.add(closed(vec![p(1.5, 3.0), p(5.5, 3.0), p(7.0, 4.5), p(12.5, 4.5), p(12.5, 11.5), p(1.5, 11.5)]));
        }
        Icon::Lock => {
            painter.rect_stroke(
                egui::Rect::from_min_max(p(3.0, 6.5), p(11.0, 12.5)),
                CornerRadius::same(1),
                stroke,
                egui::StrokeKind::Middle,
            );
            painter.add(egui::Shape::line(vec![p(4.8, 6.5), p(4.8, 3.8), p(5.8, 2.2), p(8.2, 2.2), p(9.2, 3.8), p(9.2, 6.5)], stroke));
        }
        Icon::Shield => {
            painter.add(closed(vec![p(2.5, 2.5), p(7.0, 1.0), p(11.5, 2.5), p(11.5, 7.0), p(7.0, 13.0), p(2.5, 7.0)]));
        }
    }
}
