#![allow(unused_must_use)]

use std::f64::consts::{FRAC_PI_2, PI};

use gtk4::cairo::{Context, LinearGradient};
use gtk4::prelude::*;
use luwe_shell_core::contrast;
use luwe_shell_core::model::{Rect, ThemeMode};

#[derive(Clone, Copy)]
struct Point {
    x: f64,
    y: f64,
}

impl Point {
    fn scaled(self, sx: f64, sy: f64) -> (f64, f64) {
        (self.x * sx, self.y * sy)
    }
}

fn pt(x: f64, y: f64) -> Point {
    Point { x, y }
}

enum Op {
    Curve(Point, Point, Point),
    Quad(Point, Point),
    Line(Point),
}

fn gradient(
    start: (f64, f64),
    end: (f64, f64),
    stops: &[(f64, (f64, f64, f64))],
) -> LinearGradient {
    let g = LinearGradient::new(start.0, start.1, end.0, end.1);
    for (offset, (r, g_channel, b)) in stops {
        g.add_color_stop_rgb(*offset, *r, *g_channel, *b);
    }
    g
}

pub fn wallpaper_widget(theme: ThemeMode) -> gtk4::DrawingArea {
    let area = gtk4::DrawingArea::new();
    area.set_hexpand(true);
    area.set_vexpand(true);
    area.set_draw_func(move |_, cr, width, height| {
        draw_wallpaper(cr, theme, width as f64, height as f64);
    });
    area
}

pub fn thumbnail_widget(
    theme: ThemeMode,
    width: i32,
    height: i32,
    radius: f64,
) -> gtk4::DrawingArea {
    let area = gtk4::DrawingArea::new();
    area.set_content_width(width);
    area.set_content_height(height);
    area.set_size_request(width, height);
    area.set_halign(gtk4::Align::Center);
    area.set_draw_func(move |_, cr, width, height| {
        let (width, height) = (width as f64, height as f64);
        let radius = radius.min(width / 2.0).min(height / 2.0);
        rounded_rect_path(cr, width, height, radius);
        cr.clip();
        draw_wallpaper(cr, theme, width, height);
    });
    area
}

/// Candidate panel preview screen box (C-64): a pale wallpaper backdrop with
/// the candidate strip at the selected edge.
pub fn panel_preview_widget(
    theme: ThemeMode,
    width: i32,
    height: i32,
    strip: Rect,
) -> gtk4::DrawingArea {
    let area = gtk4::DrawingArea::new();
    area.set_content_width(width);
    area.set_content_height(height);
    area.set_size_request(width, height);
    area.set_halign(gtk4::Align::Center);
    area.set_valign(gtk4::Align::Start);
    area.set_draw_func(move |_, cr, width, height| {
        let (width, height) = (width as f64, height as f64);
        let palette = contrast::palette(theme);
        let radius = 4.0_f64.min(width / 2.0).min(height / 2.0);
        rounded_rect_path(cr, width, height, radius);
        cr.clip();
        cr.set_source_rgb(
            palette.active_bg.r as f64 / 255.0,
            palette.active_bg.g as f64 / 255.0,
            palette.active_bg.b as f64 / 255.0,
        );
        cr.rectangle(0.0, 0.0, width, height);
        cr.fill();
        if theme != ThemeMode::HighContrast {
            cr.push_group();
            draw_wallpaper(cr, theme, width, height);
            cr.pop_group_to_source();
            cr.paint_with_alpha(0.22);
        }
        cr.set_source_rgb(
            palette.accent.r as f64 / 255.0,
            palette.accent.g as f64 / 255.0,
            palette.accent.b as f64 / 255.0,
        );
        cr.rectangle(strip.x, strip.y, strip.width, strip.height);
        cr.fill();
        rounded_rect_path(cr, width, height, radius);
        cr.set_source_rgb(
            palette.border.r as f64 / 255.0,
            palette.border.g as f64 / 255.0,
            palette.border.b as f64 / 255.0,
        );
        cr.set_line_width(1.0);
        cr.stroke();
    });
    area
}

fn rounded_rect_path(cr: &Context, width: f64, height: f64, radius: f64) {
    cr.new_sub_path();
    cr.arc(width - radius, radius, radius, -FRAC_PI_2, 0.0);
    cr.arc(width - radius, height - radius, radius, 0.0, FRAC_PI_2);
    cr.arc(radius, height - radius, radius, FRAC_PI_2, PI);
    cr.arc(radius, radius, radius, PI, 1.5 * PI);
    cr.close_path();
}

pub fn draw_wallpaper(cr: &Context, theme: ThemeMode, width: f64, height: f64) {
    if width <= 0.0 || height <= 0.0 {
        return;
    }
    let sx = width / 1280.0;
    let sy = height / 800.0;
    match theme {
        ThemeMode::HighContrast => {
            cr.set_source_rgb(0.0, 0.0, 0.0);
            cr.rectangle(0.0, 0.0, width, height);
            cr.fill();
        }
        ThemeMode::Light | ThemeMode::Dark => {
            let sky = gradient(
                (0.0, 0.0),
                (0.78 * width, height),
                &[
                    (0.0, (0.894, 0.957, 1.0)),
                    (0.54, (0.651, 0.831, 0.980)),
                    (1.0, (0.475, 0.600, 0.910)),
                ],
            );
            cr.set_source(&sky);
            cr.rectangle(0.0, 0.0, width, height);
            cr.fill();

            let silk = gradient(
                (0.0, 0.0),
                (width, 0.35 * height),
                &[
                    (0.0, (0.114, 0.216, 0.682)),
                    (0.38, (0.212, 0.557, 0.992)),
                    (0.74, (0.682, 0.933, 1.0)),
                    (1.0, (0.380, 0.420, 0.937)),
                ],
            );
            let fold = gradient(
                (0.0, 0.0),
                (0.23 * width, height),
                &[
                    (0.0, (0.749, 0.973, 1.0)),
                    (0.15, (0.361, 0.769, 1.0)),
                    (0.49, (0.098, 0.451, 0.933)),
                    (0.78, (0.098, 0.235, 0.722)),
                    (1.0, (0.020, 0.086, 0.376)),
                ],
            );
            ribbon(
                cr,
                &silk,
                sx,
                sy,
                pt(110.0, 800.0),
                &[
                    Op::Curve(pt(260.0, 622.0), pt(331.0, 13.0), pt(761.0, 105.0)),
                    Op::Curve(pt(1191.0, 197.0), pt(1044.0, 583.0), pt(1280.0, 260.0)),
                    Op::Line(pt(1280.0, 800.0)),
                ],
            );
            ribbon(
                cr,
                &fold,
                sx,
                sy,
                pt(136.0, 800.0),
                &[
                    Op::Curve(pt(130.0, 506.0), pt(578.0, 721.0), pt(520.0, 324.0)),
                    Op::Curve(pt(462.0, -73.0), pt(982.0, 87.0), pt(1023.0, 364.0)),
                    Op::Quad(pt(1100.0, 680.0), pt(1280.0, 364.0)),
                    Op::Line(pt(1280.0, 800.0)),
                ],
            );
            ribbon(
                cr,
                &silk,
                sx,
                sy,
                pt(180.0, 800.0),
                &[
                    Op::Curve(pt(70.0, 491.0), pt(460.0, 433.0), pt(721.0, 459.0)),
                    Op::Curve(pt(982.0, 485.0), pt(988.0, 704.0), pt(1181.0, 239.0)),
                    Op::Quad(pt(860.0, 603.0), pt(848.0, 800.0)),
                ],
            );
            ribbon(
                cr,
                &fold,
                sx,
                sy,
                pt(251.0, 800.0),
                &[
                    Op::Curve(pt(147.0, 469.0), pt(509.0, 461.0), pt(765.0, 524.0)),
                    Op::Curve(pt(1021.0, 587.0), pt(1083.0, 470.0), pt(1173.0, 361.0)),
                    Op::Quad(pt(1088.0, 782.0), pt(838.0, 800.0)),
                ],
            );
            ribbon(
                cr,
                &silk,
                sx,
                sy,
                pt(188.0, 800.0),
                &[
                    Op::Curve(pt(397.0, 510.0), pt(692.0, 838.0), pt(900.0, 540.0)),
                    Op::Curve(pt(1108.0, 242.0), pt(1077.0, 123.0), pt(1280.0, 60.0)),
                    Op::Line(pt(1280.0, 800.0)),
                ],
            );
            ribbon(
                cr,
                &fold,
                sx,
                sy,
                pt(357.0, 800.0),
                &[
                    Op::Curve(pt(616.0, 629.0), pt(843.0, 887.0), pt(1009.0, 485.0)),
                    Op::Curve(pt(1175.0, 83.0), pt(1222.0, 209.0), pt(1280.0, 229.0)),
                    Op::Line(pt(1280.0, 800.0)),
                ],
            );
            ribbon(
                cr,
                &silk,
                sx,
                sy,
                pt(814.0, 800.0),
                &[
                    Op::Curve(pt(1034.0, 566.0), pt(1151.0, 743.0), pt(1280.0, 460.0)),
                    Op::Line(pt(1280.0, 800.0)),
                ],
            );
        }
    }
}

fn ribbon(cr: &Context, source: &LinearGradient, sx: f64, sy: f64, start: Point, ops: &[Op]) {
    cr.set_source(source);
    let (x, y) = start.scaled(sx, sy);
    cr.move_to(x, y);
    let mut cx = start.x;
    let mut cy = start.y;
    for op in ops {
        match *op {
            Op::Curve(c1, c2, end) => {
                let (x1, y1) = c1.scaled(sx, sy);
                let (x2, y2) = c2.scaled(sx, sy);
                let (ex, ey) = end.scaled(sx, sy);
                cr.curve_to(x1, y1, x2, y2, ex, ey);
                cx = end.x;
                cy = end.y;
            }
            Op::Quad(control, end) => {
                let c1 = pt(
                    cx + 2.0 / 3.0 * (control.x - cx),
                    cy + 2.0 / 3.0 * (control.y - cy),
                );
                let c2 = pt(
                    end.x + 2.0 / 3.0 * (control.x - end.x),
                    end.y + 2.0 / 3.0 * (control.y - end.y),
                );
                let (x1, y1) = c1.scaled(sx, sy);
                let (x2, y2) = c2.scaled(sx, sy);
                let (ex, ey) = end.scaled(sx, sy);
                cr.curve_to(x1, y1, x2, y2, ex, ey);
                cx = end.x;
                cy = end.y;
            }
            Op::Line(end) => {
                let (ex, ey) = end.scaled(sx, sy);
                cr.line_to(ex, ey);
                cx = end.x;
                cy = end.y;
            }
        }
    }
    let _ = (cx, cy);
    cr.close_path();
    cr.fill();
}
