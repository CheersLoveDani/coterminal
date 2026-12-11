//! The shared look of window furniture: top-bar buttons, dialogs, settings rows.
use crate::icons;
use crate::theme::{self, alpha, mix, round};
use egui::{Align2, Color32, FontFamily, FontId, Painter, Pos2, Rect, Response, RichText, Sense, Stroke, TextStyle, Ui, pos2, vec2};

#[derive(Clone, Copy)]
pub enum Glyph {
    Plus,
    Grid,
    Split,
    Gear,
    Close,
    /// A window with a title strip: put this tab back in the main window.
    Dock,
}

fn draw(p: &Painter, glyph: Glyph, c: Pos2, color: Color32) {
    let s = Stroke::new(1.3, color);
    match glyph {
        Glyph::Plus => icons::plus(p, c, 5.0, Stroke::new(1.4, color)),
        Glyph::Grid => {
            for (dx, dy) in [(-3.4, -3.4), (3.4, -3.4), (-3.4, 3.4), (3.4, 3.4)] {
                p.rect_stroke(Rect::from_center_size(c + vec2(dx, dy), vec2(4.8, 4.8)), 1, s, egui::StrokeKind::Middle);
            }
        }
        Glyph::Split => {
            p.rect_stroke(Rect::from_center_size(c, vec2(13.0, 11.0)), 2, s, egui::StrokeKind::Middle);
            p.line_segment([c + vec2(0.0, -5.5), c + vec2(0.0, 5.5)], s);
        }
        Glyph::Gear => {
            p.circle_stroke(c, 1.9, s);
            p.circle_stroke(c, 4.3, s);
            for k in 0..8 {
                let a = k as f32 * std::f32::consts::TAU / 8.0;
                let d = vec2(a.cos(), a.sin());
                p.line_segment([c + d * 4.6, c + d * 6.3], Stroke::new(1.8, color));
            }
        }
        Glyph::Dock => {
            let r = Rect::from_center_size(c, vec2(13.0, 11.0));
            p.rect_stroke(r, 2, s, egui::StrokeKind::Middle);
            p.rect_filled(Rect::from_min_max(r.min, pos2(r.right(), r.top() + 3.5)), 1, color);
        }
        Glyph::Close => {
            p.line_segment([c + vec2(-4.0, -4.0), c + vec2(4.0, 4.0)], s);
            p.line_segment([c + vec2(-4.0, 4.0), c + vec2(4.0, -4.0)], s);
        }
    }
}

/// Text inside dialogs and menus uses the UI face; only `.monospace()` text keeps the terminal face.
pub fn ui_text(ui: &mut Ui) {
    let family = FontFamily::Name("ui".into());
    let style = ui.style_mut();
    for (text_style, size) in [(TextStyle::Body, 13.5), (TextStyle::Button, 13.0), (TextStyle::Small, 11.5), (TextStyle::Heading, 15.0)] {
        style.text_styles.insert(text_style, FontId::new(size, family.clone()));
    }
    style.text_styles.insert(TextStyle::Monospace, FontId::new(12.5, FontFamily::Monospace));
}

/// A borderless icon button, optionally with a short label beside the icon.
pub fn tool_button(ui: &mut Ui, glyph: Glyph, label: Option<&str>, enabled: bool) -> Response {
    let th = theme::cur();
    let galley = label.map(|l| ui.painter().layout_no_wrap(l.to_string(), theme::ui_bold(12.5), Color32::PLACEHOLDER));
    let width = 30.0 + galley.as_ref().map_or(0.0, |g| g.size().x + 7.0);
    let (rect, resp) = ui.allocate_exact_size(vec2(width, 26.0), if enabled { Sense::click() } else { Sense::hover() });
    let t = ui.ctx().animate_bool_with_time(resp.id.with("hover"), enabled && resp.hovered(), 0.1);
    let p = ui.painter();
    p.rect_filled(rect, round(7), alpha(Color32::WHITE, 0.09 * t));
    let color = if enabled { mix(mix(th.dim, th.text, 0.5), Color32::WHITE, t) } else { alpha(th.dim, 0.4) };
    draw(p, glyph, pos2(rect.left() + 15.0, rect.center().y), color);
    if let Some(g) = galley {
        p.galley(pos2(rect.left() + 28.0, rect.center().y - g.size().y / 2.0), g, color);
    }
    if enabled { resp.on_hover_cursor(egui::CursorIcon::PointingHand) } else { resp }
}

/// Title and close button for a dialog. Returns true when close was clicked.
pub fn window_header(ui: &mut Ui, title: &str) -> bool {
    let th = theme::cur();
    let mut close = false;
    ui.horizontal(|ui| {
        ui.label(RichText::new(title).font(theme::ui_bold(15.0)).color(mix(th.text, Color32::WHITE, 0.7)));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            close = tool_button(ui, Glyph::Close, None, true).on_hover_text("Close (Esc)").clicked();
        });
    });
    ui.add_space(6.0);
    let y = ui.cursor().top();
    let full = ui.max_rect();
    ui.painter().line_segment([pos2(full.left(), y), pos2(full.right(), y)], Stroke::new(1.0, th.border));
    ui.add_space(2.0);
    close
}

pub fn section(ui: &mut Ui, title: &str, hint: &str) {
    let th = theme::cur();
    ui.add_space(16.0);
    ui.label(RichText::new(title).font(theme::ui_bold(13.5)).color(mix(th.text, Color32::WHITE, 0.6)));
    if !hint.is_empty() {
        ui.label(RichText::new(hint).small().color(th.dim));
    }
    ui.add_space(4.0);
}

/// A setting: its name in a fixed column on the left, the control on the right.
pub fn row<R>(ui: &mut Ui, label: &str, add: impl FnOnce(&mut Ui) -> R) -> R {
    let th = theme::cur();
    ui.horizontal(|ui| {
        let (r, _) = ui.allocate_exact_size(vec2(180.0, 28.0), Sense::hover());
        ui.painter().text(r.left_center(), Align2::LEFT_CENTER, label, theme::ui_font(13.0), mix(th.dim, th.text, 0.65));
        add(ui)
    })
    .inner
}

/// A joined row of choices. Returns the one clicked this frame.
pub fn segmented(ui: &mut Ui, labels: &[String], selected: Option<usize>) -> Option<usize> {
    let th = theme::cur();
    let galleys: Vec<_> = labels.iter().map(|l| ui.painter().layout_no_wrap(l.clone(), theme::ui_font(12.5), Color32::PLACEHOLDER)).collect();
    let widths: Vec<f32> = galleys.iter().map(|g| (g.size().x + 22.0).max(38.0)).collect();
    let (rect, outer) = ui.allocate_exact_size(vec2(widths.iter().sum::<f32>() + 4.0, 28.0), Sense::hover());
    let r = round(8);
    ui.painter().rect_filled(rect, r, alpha(Color32::WHITE, 0.04));
    ui.painter().rect_stroke(rect, r, Stroke::new(1.0, th.border), egui::StrokeKind::Inside);
    let mut x = rect.left() + 2.0;
    let mut picked = None;
    for (i, (galley, w)) in galleys.into_iter().zip(widths).enumerate() {
        let cell = Rect::from_min_size(pos2(x, rect.top() + 2.0), vec2(w, 24.0));
        x += w;
        let resp = ui.interact(cell, outer.id.with(i), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
        let on = selected == Some(i);
        if on {
            ui.painter().rect_filled(cell, r.saturating_sub(2), mix(th.pane_bg, th.info, 0.38));
        } else if resp.hovered() {
            ui.painter().rect_filled(cell, r.saturating_sub(2), alpha(Color32::WHITE, 0.07));
        }
        let color = if on { Color32::WHITE } else { mix(th.dim, th.text, 0.6) };
        ui.painter().galley(pos2(cell.center().x - galley.size().x / 2.0, cell.center().y - galley.size().y / 2.0), galley, color);
        if resp.clicked() {
            picked = Some(i);
        }
    }
    picked
}

/// A switch with its label. Returns true when it was flipped.
pub fn toggle(ui: &mut Ui, on: &mut bool, label: &str) -> bool {
    let th = theme::cur();
    let galley = ui.painter().layout_no_wrap(label.to_string(), theme::ui_font(13.0), Color32::PLACEHOLDER);
    let (rect, resp) = ui.allocate_exact_size(vec2(32.0 + 10.0 + galley.size().x, 28.0), Sense::click());
    let flipped = resp.clicked();
    if flipped {
        *on = !*on;
    }
    let t = ui.ctx().animate_bool_with_time(resp.id.with("on"), *on, 0.12);
    let track = Rect::from_min_size(pos2(rect.left(), rect.center().y - 9.0), vec2(32.0, 18.0));
    let p = ui.painter();
    p.rect_filled(track, round(9), mix(mix(th.pane_bg, Color32::WHITE, 0.16), mix(th.pane_bg, th.info, 0.75), t));
    let knob = Rect::from_min_size(pos2(track.left() + 2.0 + 14.0 * t, track.top() + 2.0), vec2(14.0, 14.0));
    p.rect_filled(knob, round(7), mix(mix(th.dim, Color32::WHITE, 0.5), Color32::WHITE, t));
    p.galley(pos2(track.right() + 10.0, rect.center().y - galley.size().y / 2.0), galley, th.text);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    flipped
}
