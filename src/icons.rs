//! Small line icons drawn with the painter, so they stay crisp at any scale and take the theme's colours.
use egui::{Color32, Painter, Pos2, Rect, Stroke, StrokeKind, vec2};

const W: f32 = 1.3;

pub fn plus(p: &Painter, c: Pos2, arm: f32, stroke: Stroke) {
    p.line_segment([c - vec2(arm, 0.0), c + vec2(arm, 0.0)], stroke);
    p.line_segment([c - vec2(0.0, arm), c + vec2(0.0, arm)], stroke);
}

pub fn folder(p: &Painter, c: Pos2, color: Color32) {
    let s = Stroke::new(W, color);
    let body = Rect::from_center_size(c + vec2(0.0, 1.0), vec2(13.0, 9.0));
    p.rect_stroke(body, 2, s, StrokeKind::Middle);
    let tl = body.left_top();
    p.line_segment([tl + vec2(0.5, 0.0), tl + vec2(1.5, -2.5)], s);
    p.line_segment([tl + vec2(1.5, -2.5), tl + vec2(5.0, -2.5)], s);
    p.line_segment([tl + vec2(5.0, -2.5), tl + vec2(6.5, 0.0)], s);
}

pub fn bubble(p: &Painter, c: Pos2, color: Color32) {
    let s = Stroke::new(W, color);
    let body = Rect::from_center_size(c - vec2(0.0, 1.0), vec2(13.0, 9.0));
    p.rect_stroke(body, 3, s, StrokeKind::Middle);
    let bl = body.left_bottom();
    p.line_segment([bl + vec2(3.0, 0.0), bl + vec2(2.0, 3.0)], s);
    p.line_segment([bl + vec2(2.0, 3.0), bl + vec2(6.0, 0.0)], s);
}

pub fn home(p: &Painter, c: Pos2, color: Color32) {
    let s = Stroke::new(W, color);
    let line = |points: &[(f32, f32)]| {
        for pair in points.windows(2) {
            p.line_segment([c + vec2(pair[0].0, pair[0].1), c + vec2(pair[1].0, pair[1].1)], s);
        }
    };
    line(&[(-7.0, 0.0), (0.0, -6.5), (7.0, 0.0)]);
    line(&[(-5.0, -1.5), (-5.0, 6.0), (5.0, 6.0), (5.0, -1.5)]);
    line(&[(-1.6, 6.0), (-1.6, 2.0), (1.6, 2.0), (1.6, 6.0)]);
}

/// A ticked circle: Claude checks with you first.
pub fn ask(p: &Painter, c: Pos2, color: Color32) {
    let s = Stroke::new(W, color);
    p.circle_stroke(c, 5.5, s);
    p.line_segment([c + vec2(-2.6, 0.2), c + vec2(-0.8, 2.0)], s);
    p.line_segment([c + vec2(-0.8, 2.0), c + vec2(2.8, -2.0)], s);
}

pub fn warn(p: &Painter, c: Pos2, color: Color32) {
    let s = Stroke::new(W, color);
    let (top, left, right) = (c + vec2(0.0, -5.5), c + vec2(-6.0, 4.5), c + vec2(6.0, 4.5));
    p.line_segment([top, left], s);
    p.line_segment([left, right], s);
    p.line_segment([right, top], s);
    p.line_segment([c + vec2(0.0, -1.8), c + vec2(0.0, 1.2)], s);
    p.circle_filled(c + vec2(0.0, 3.0), 0.8, color);
}

/// A four-point spark, for the model.
pub fn spark(p: &Painter, c: Pos2, color: Color32) {
    let s = Stroke::new(W, color);
    p.line_segment([c - vec2(0.0, 5.5), c + vec2(0.0, 5.5)], s);
    p.line_segment([c - vec2(5.5, 0.0), c + vec2(5.5, 0.0)], s);
    p.line_segment([c - vec2(2.6, 2.6), c + vec2(2.6, 2.6)], Stroke::new(1.0, color));
    p.line_segment([c + vec2(-2.6, 2.6), c + vec2(2.6, -2.6)], Stroke::new(1.0, color));
}

pub fn terminal(p: &Painter, c: Pos2, color: Color32) {
    let s = Stroke::new(W, color);
    p.line_segment([c + vec2(-5.0, -3.5), c + vec2(-1.0, 0.0)], s);
    p.line_segment([c + vec2(-1.0, 0.0), c + vec2(-5.0, 3.5)], s);
    p.line_segment([c + vec2(1.0, 4.0), c + vec2(5.5, 4.0)], s);
}

#[derive(Clone, Copy)]
pub enum Icon {
    Folder,
    Ask,
    Warn,
    Spark,
    Terminal,
}

pub fn draw(p: &Painter, icon: Icon, c: Pos2, color: Color32) {
    match icon {
        Icon::Folder => folder(p, c, color),
        Icon::Ask => ask(p, c, color),
        Icon::Warn => warn(p, c, color),
        Icon::Spark => spark(p, c, color),
        Icon::Terminal => terminal(p, c, color),
    }
}
