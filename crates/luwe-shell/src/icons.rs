#![allow(unused_must_use)]

use std::f64::consts::FRAC_PI_2;

use gtk4::cairo::{Context, LineCap, LineJoin, LinearGradient};
use gtk4::prelude::*;
use gtk4::DrawingArea;
use luwe_shell_core::contrast::Rgb;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Icon {
    Brand,
    Files,
    Trash,
    Drive,
    Settings,
    Terminal,
    Browser,
    Editor,
    Guide,
    Wifi,
    Sound,
    Battery,
    Bell,
    Check,
    Warn,
    Moon,
    Camera,
    User,
    Power,
    Search,
    Home,
    Doc,
    Folder,
    Grid,
    Remote,
    ShareControl,
    ShareWatch,
    SharePending,
    ShareMixed,
    Plus,
    Screen,
    Info,
    Down,
    Art,
    Copy,
    List,
    Sort,
    Generic,
}

pub fn app_icon(app_id: &str, app_name: &str) -> Icon {
    let id = app_id.to_ascii_lowercase();
    let known = match id.as_str() {
        "files" => Some(Icon::Files),
        "terminal" => Some(Icon::Terminal),
        "editor" => Some(Icon::Editor),
        "browser" => Some(Icon::Browser),
        "settings" => Some(Icon::Settings),
        "guide" => Some(Icon::Guide),
        "music" | "photos" | "image" => Some(Icon::Art),
        "notes" | "text" => Some(Icon::Doc),
        "calculator" => Some(Icon::Grid),
        _ => None,
    };
    if let Some(icon) = known {
        return icon;
    }
    match app_name {
        "文件" => Icon::Files,
        "终端" => Icon::Terminal,
        "编辑器" => Icon::Editor,
        "浏览器" => Icon::Browser,
        "设置" => Icon::Settings,
        "指南" => Icon::Guide,
        "音乐" | "图像" => Icon::Art,
        "笔记" => Icon::Doc,
        "计算器" => Icon::Grid,
        _ => Icon::Generic,
    }
}

pub fn app_icon_widget(
    app_id: &str,
    app_name: &str,
    icon_name: Option<&str>,
    size: i32,
    color: Rgb,
) -> gtk4::Widget {
    if let Some(name) = icon_name.map(str::trim).filter(|name| !name.is_empty()) {
        if let Some(image) = original_icon_widget(name, size) {
            return image.upcast();
        }
    }
    let fallback = icon_widget(app_icon(app_id, app_name), size, color);
    fallback.set_widget_name("app-icon:fallback");
    fallback.upcast()
}

fn original_icon_widget(name: &str, size: i32) -> Option<gtk4::Image> {
    let image = if name.contains('/') {
        let path = std::path::Path::new(name);
        if !path.is_file() {
            return None;
        }
        let texture = gtk4::gdk::Texture::from_filename(path).ok()?;
        if texture.width() <= 0 || texture.height() <= 0 {
            return None;
        }
        gtk4::Image::from_paintable(Some(&texture))
    } else {
        let display = gtk4::gdk::Display::default()?;
        let theme = gtk4::IconTheme::for_display(&display);
        if !theme.has_icon(name) {
            return None;
        }
        let paintable = theme.lookup_icon(
            name,
            &[],
            size,
            1,
            gtk4::TextDirection::Ltr,
            gtk4::IconLookupFlags::empty(),
        );
        gtk4::Image::from_paintable(Some(&paintable))
    };
    image.set_pixel_size(size);
    image.set_size_request(size, size);
    image.set_halign(gtk4::Align::Center);
    image.set_valign(gtk4::Align::Center);
    image.set_widget_name("app-icon:original");
    Some(image)
}

pub fn icon_widget(icon: Icon, size: i32, color: Rgb) -> DrawingArea {
    let area = DrawingArea::new();
    area.set_content_width(size);
    area.set_content_height(size);
    area.set_size_request(size, size);
    area.set_halign(gtk4::Align::Center);
    area.set_valign(gtk4::Align::Center);
    area.set_draw_func(move |_, cr, width, height| {
        draw_icon(cr, icon, color, width as f64, height as f64);
    });
    area
}

fn rgb(color: Rgb) -> (f64, f64, f64) {
    (
        color.r as f64 / 255.0,
        color.g as f64 / 255.0,
        color.b as f64 / 255.0,
    )
}

fn set_color(cr: &Context, color: Rgb) {
    let (r, g, b) = rgb(color);
    cr.set_source_rgb(r, g, b);
}

fn hex(value: u32) -> (f64, f64, f64) {
    (
        ((value >> 16) & 0xff) as f64 / 255.0,
        ((value >> 8) & 0xff) as f64 / 255.0,
        (value & 0xff) as f64 / 255.0,
    )
}

fn linear_gradient(start: (f64, f64), end: (f64, f64), stops: &[(f64, u32)]) -> LinearGradient {
    let gradient = LinearGradient::new(start.0, start.1, end.0, end.1);
    for (offset, color) in stops {
        let (r, g, b) = hex(*color);
        gradient.add_color_stop_rgb(*offset, r, g, b);
    }
    gradient
}

fn rounded_rect(cr: &Context, x: f64, y: f64, width: f64, height: f64, radius: f64) {
    let r = radius.min(width / 2.0).min(height / 2.0);
    cr.new_sub_path();
    cr.arc(x + width - r, y + r, r, -FRAC_PI_2, 0.0);
    cr.arc(x + width - r, y + height - r, r, 0.0, FRAC_PI_2);
    cr.arc(x + r, y + height - r, r, FRAC_PI_2, std::f64::consts::PI);
    cr.arc(x + r, y + r, r, std::f64::consts::PI, 3.0 * FRAC_PI_2);
    cr.close_path();
}

fn stroke_style(cr: &Context) {
    cr.set_line_width(1.65);
    cr.set_line_cap(LineCap::Round);
    cr.set_line_join(LineJoin::Round);
}

fn quad_to(cr: &Context, cx: f64, cy: f64, x: f64, y: f64) {
    let (sx, sy) = cr.current_point().unwrap_or((0.0, 0.0));
    cr.curve_to(
        sx + 2.0 / 3.0 * (cx - sx),
        sy + 2.0 / 3.0 * (cy - sy),
        x + 2.0 / 3.0 * (cx - x),
        y + 2.0 / 3.0 * (cy - y),
        x,
        y,
    );
}

pub fn draw_icon(cr: &Context, icon: Icon, color: Rgb, width: f64, height: f64) {
    match icon {
        Icon::Brand
        | Icon::Files
        | Icon::Trash
        | Icon::Settings
        | Icon::Terminal
        | Icon::Browser
        | Icon::Editor
        | Icon::Guide
        | Icon::Art
        | Icon::Generic => {
            draw_app_icon(cr, icon, color, width, height);
        }
        Icon::ShareControl | Icon::ShareWatch | Icon::SharePending | Icon::ShareMixed => {
            cr.save();
            let scale = width.min(height) / 20.0;
            cr.scale(scale, scale);
            set_color(cr, color);
            cr.set_line_width(1.7);
            cr.set_line_cap(LineCap::Round);
            cr.set_line_join(LineJoin::Round);
            draw_share(cr, icon);
            cr.restore();
        }
        _ => {
            cr.save();
            let scale = width.min(height) / 24.0;
            cr.scale(scale, scale);
            set_color(cr, color);
            stroke_style(cr);
            draw_line_icon(cr, icon);
            cr.restore();
        }
    }
}

fn draw_share(cr: &Context, icon: Icon) {
    match icon {
        Icon::ShareControl => {
            cr.move_to(2.0, 15.0);
            cr.line_to(2.0, 3.0);
            cr.line_to(18.0, 3.0);
            cr.line_to(18.0, 10.0);
            cr.move_to(2.0, 15.0);
            cr.line_to(8.0, 15.0);
            cr.move_to(5.0, 18.0);
            cr.line_to(8.0, 18.0);
            cr.move_to(13.0, 8.0);
            cr.line_to(18.0, 10.0);
            cr.line_to(15.5, 11.3);
            cr.line_to(17.5, 14.5);
            cr.line_to(15.5, 15.6);
            cr.line_to(13.5, 12.5);
            cr.line_to(12.0, 14.2);
            cr.close_path();
            cr.stroke();
        }
        Icon::ShareWatch => {
            cr.move_to(1.0, 10.0);
            quad_to(cr, 10.0, -4.0, 19.0, 10.0);
            quad_to(cr, 10.0, 24.0, 1.0, 10.0);
            cr.close_path();
            cr.stroke();
            cr.arc(10.0, 10.0, 3.0, 0.0, 2.0 * std::f64::consts::PI);
            cr.stroke();
        }
        Icon::SharePending => {
            cr.arc(10.0, 10.0, 9.0, 0.0, 2.0 * std::f64::consts::PI);
            cr.stroke();
            cr.move_to(10.0, 5.0);
            cr.line_to(10.0, 10.0);
            cr.line_to(14.0, 12.0);
            cr.stroke();
        }
        Icon::ShareMixed => {
            cr.move_to(2.0, 12.0);
            cr.line_to(2.0, 2.0);
            cr.line_to(14.0, 2.0);
            cr.line_to(14.0, 5.0);
            cr.move_to(6.0, 7.0);
            cr.line_to(18.0, 7.0);
            cr.line_to(18.0, 18.0);
            cr.line_to(6.0, 18.0);
            cr.close_path();
            cr.stroke();
            cr.move_to(9.0, 12.5);
            cr.line_to(15.0, 12.5);
            cr.move_to(12.0, 9.5);
            cr.line_to(12.0, 15.5);
            cr.stroke();
        }
        _ => {}
    }
}

fn draw_app_icon(cr: &Context, icon: Icon, color: Rgb, width: f64, height: f64) {
    let scale = width.min(height) / 32.0;
    cr.save();
    cr.scale(scale, scale);

    match icon {
        Icon::Brand => {
            let (r, g, b) = hex(0x1376D0);
            cr.set_source_rgb(r, g, b);
            cr.move_to(2.0, 22.0);
            cr.line_to(12.0, 4.0);
            cr.line_to(21.0, 4.0);
            cr.line_to(10.0, 25.0);
            cr.line_to(4.0, 25.0);
            cr.close_path();
            cr.fill();

            let (r, g, b) = hex(0x4738A7);
            cr.set_source_rgb(r, g, b);
            cr.move_to(10.0, 25.0);
            cr.line_to(16.0, 13.0);
            cr.line_to(22.0, 22.0);
            cr.line_to(17.0, 29.0);
            cr.close_path();
            cr.fill();

            let (r, g, b) = hex(0x429DEA);
            cr.set_source_rgb(r, g, b);
            cr.move_to(17.0, 29.0);
            cr.line_to(26.0, 10.0);
            cr.line_to(31.0, 12.0);
            cr.line_to(23.0, 29.0);
            cr.close_path();
            cr.fill();

            let (r, g, b) = hex(0x88D8FD);
            cr.set_source_rgb(r, g, b);
            cr.move_to(12.0, 4.0);
            cr.line_to(16.0, 13.0);
            cr.line_to(21.0, 4.0);
            cr.close_path();
            cr.fill();
        }
        Icon::Files => {
            let (r, g, b) = hex(0xEAA027);
            cr.set_source_rgb(r, g, b);
            cr.move_to(2.0, 9.0);
            quad_to(cr, 2.0, 6.0, 5.0, 6.0);
            cr.line_to(13.0, 6.0);
            cr.line_to(17.0, 10.0);
            cr.line_to(27.0, 10.0);
            quad_to(cr, 30.0, 10.0, 30.0, 13.0);
            cr.line_to(30.0, 25.0);
            cr.line_to(2.0, 25.0);
            cr.close_path();
            cr.fill();

            let gradient = linear_gradient(
                (0.0, 0.0),
                (22.4, 32.0),
                &[(0.0, 0xFFDC76), (1.0, 0xED9B1C)],
            );
            cr.set_source(&gradient);
            cr.move_to(2.0, 13.0);
            quad_to(cr, 2.0, 11.0, 5.0, 11.0);
            cr.line_to(27.0, 11.0);
            quad_to(cr, 30.0, 11.0, 30.0, 14.0);
            cr.line_to(30.0, 24.0);
            quad_to(cr, 30.0, 27.0, 27.0, 27.0);
            cr.line_to(5.0, 27.0);
            quad_to(cr, 2.0, 27.0, 2.0, 24.0);
            cr.close_path();
            cr.fill();

            cr.set_source_rgb(1.0, 0.953, 0.761);
            cr.set_line_width(0.8);
            cr.move_to(4.0, 13.0);
            cr.line_to(28.0, 13.0);
            cr.stroke();
        }
        Icon::Settings => {
            let gradient = linear_gradient(
                (0.0, 0.0),
                (22.4, 32.0),
                &[(0.0, 0x8EBCF8), (1.0, 0x2367AE)],
            );
            cr.set_source(&gradient);
            rounded_rect(cr, 2.0, 3.0, 28.0, 26.0, 6.0);
            cr.fill();
            cr.save();
            cr.translate(6.5, 6.5);
            cr.scale(0.792, 0.792);
            cr.set_source_rgb(1.0, 1.0, 1.0);
            stroke_style(cr);
            cr.move_to(3.0, 7.0);
            cr.line_to(10.0, 7.0);
            cr.move_to(16.0, 7.0);
            cr.line_to(21.0, 7.0);
            cr.new_sub_path();
            cr.arc(13.0, 7.0, 3.0, 0.0, 2.0 * std::f64::consts::PI);
            cr.new_sub_path();
            cr.arc(9.0, 17.0, 3.0, 0.0, 2.0 * std::f64::consts::PI);
            cr.move_to(3.0, 17.0);
            cr.line_to(6.0, 17.0);
            cr.move_to(12.0, 17.0);
            cr.line_to(21.0, 17.0);
            cr.stroke();
            cr.restore();
        }
        Icon::Terminal => {
            let gradient = linear_gradient(
                (0.0, 0.0),
                (22.4, 32.0),
                &[(0.0, 0x42516A), (1.0, 0x192235)],
            );
            cr.set_source(&gradient);
            rounded_rect(cr, 2.0, 3.0, 28.0, 26.0, 6.0);
            cr.fill();
            cr.save();
            cr.translate(6.5, 6.5);
            cr.scale(0.792, 0.792);
            cr.set_source_rgb(1.0, 1.0, 1.0);
            stroke_style(cr);
            cr.move_to(4.0, 6.0);
            cr.line_to(10.0, 12.0);
            cr.line_to(4.0, 18.0);
            cr.move_to(13.0, 18.0);
            cr.line_to(20.0, 18.0);
            cr.stroke();
            cr.restore();
        }
        Icon::Browser => {
            let gradient = linear_gradient(
                (0.0, 0.0),
                (22.4, 32.0),
                &[(0.0, 0x38BEAF), (1.0, 0x176F9C)],
            );
            cr.set_source(&gradient);
            rounded_rect(cr, 2.0, 3.0, 28.0, 26.0, 6.0);
            cr.fill();
            cr.save();
            cr.translate(6.5, 6.5);
            cr.scale(0.792, 0.792);
            cr.set_source_rgb(1.0, 1.0, 1.0);
            stroke_style(cr);
            cr.arc(12.0, 12.0, 10.0, 0.0, 2.0 * std::f64::consts::PI);
            cr.stroke();
            cr.move_to(2.0, 12.0);
            cr.line_to(22.0, 12.0);
            cr.stroke();
            cr.move_to(12.0, 2.0);
            cr.curve_to(18.0, 8.0, 18.0, 16.0, 12.0, 22.0);
            cr.curve_to(6.0, 16.0, 6.0, 8.0, 12.0, 2.0);
            cr.close_path();
            cr.stroke();
            cr.restore();
        }
        Icon::Editor => {
            let gradient = linear_gradient(
                (0.0, 0.0),
                (22.4, 32.0),
                &[(0.0, 0xB194E4), (1.0, 0x7446AD)],
            );
            cr.set_source(&gradient);
            rounded_rect(cr, 2.0, 3.0, 28.0, 26.0, 6.0);
            cr.fill();
            cr.save();
            cr.translate(6.5, 6.5);
            cr.scale(0.792, 0.792);
            cr.set_source_rgb(1.0, 1.0, 1.0);
            stroke_style(cr);
            cr.move_to(4.0, 15.0);
            cr.line_to(3.0, 21.0);
            cr.line_to(9.0, 20.0);
            cr.line_to(21.0, 8.0);
            cr.line_to(16.0, 3.0);
            cr.close_path();
            cr.move_to(13.0, 6.0);
            cr.line_to(18.0, 11.0);
            cr.stroke();
            cr.restore();
        }
        Icon::Guide => {
            let gradient = linear_gradient(
                (0.0, 0.0),
                (22.4, 32.0),
                &[(0.0, 0x68BAD9), (1.0, 0x2267A0)],
            );
            cr.set_source(&gradient);
            rounded_rect(cr, 2.0, 3.0, 28.0, 26.0, 6.0);
            cr.fill();
            cr.save();
            cr.translate(6.5, 6.5);
            cr.scale(0.792, 0.792);
            cr.set_source_rgb(1.0, 1.0, 1.0);
            stroke_style(cr);
            cr.move_to(3.0, 4.0);
            quad_to(cr, 8.0, 3.0, 12.0, 6.0);
            quad_to(cr, 16.0, 3.0, 21.0, 4.0);
            cr.line_to(21.0, 18.0);
            quad_to(cr, 16.0, 17.0, 12.0, 20.0);
            quad_to(cr, 8.0, 17.0, 3.0, 18.0);
            cr.close_path();
            cr.move_to(12.0, 6.0);
            cr.line_to(12.0, 20.0);
            cr.stroke();
            cr.restore();
        }
        Icon::Trash => {
            let gradient = linear_gradient(
                (0.0, 0.0),
                (22.4, 32.0),
                &[(0.0, 0xC7E1EF), (1.0, 0x81A3B9)],
            );
            cr.set_source(&gradient);
            rounded_rect(cr, 2.0, 3.0, 28.0, 26.0, 6.0);
            cr.fill();
            cr.save();
            cr.translate(6.5, 6.5);
            cr.scale(0.792, 0.792);
            cr.set_source_rgb(1.0, 1.0, 1.0);
            stroke_style(cr);
            cr.move_to(4.0, 7.0);
            cr.line_to(20.0, 7.0);
            cr.move_to(9.0, 7.0);
            cr.line_to(9.0, 4.0);
            cr.line_to(15.0, 4.0);
            cr.line_to(15.0, 7.0);
            cr.move_to(6.0, 7.0);
            cr.line_to(7.0, 21.0);
            cr.line_to(17.0, 21.0);
            cr.line_to(18.0, 7.0);
            cr.move_to(10.0, 11.0);
            cr.line_to(10.0, 17.0);
            cr.move_to(14.0, 11.0);
            cr.line_to(14.0, 17.0);
            cr.stroke();
            cr.restore();
        }
        Icon::Art => {
            let gradient = linear_gradient(
                (0.0, 0.0),
                (22.4, 32.0),
                &[(0.0, 0xB194E4), (1.0, 0x7446AD)],
            );
            cr.set_source(&gradient);
            rounded_rect(cr, 2.0, 3.0, 28.0, 26.0, 6.0);
            cr.fill();
            cr.save();
            cr.translate(6.5, 6.5);
            cr.scale(0.792, 0.792);
            cr.set_source_rgb(1.0, 1.0, 1.0);
            stroke_style(cr);
            cr.move_to(3.0, 4.0);
            cr.line_to(21.0, 4.0);
            cr.line_to(21.0, 20.0);
            cr.line_to(3.0, 20.0);
            cr.close_path();
            cr.move_to(3.0, 17.0);
            cr.line_to(9.0, 10.0);
            cr.line_to(14.0, 16.0);
            cr.line_to(17.0, 13.0);
            cr.line_to(21.0, 17.0);
            cr.new_sub_path();
            cr.arc(16.0, 8.0, 1.0, 0.0, 2.0 * std::f64::consts::PI);
            cr.stroke();
            cr.restore();
        }
        Icon::Generic => {
            let gradient = linear_gradient(
                (0.0, 0.0),
                (22.4, 32.0),
                &[(0.0, 0x8EBCF8), (1.0, 0x2367AE)],
            );
            cr.set_source(&gradient);
            rounded_rect(cr, 2.0, 3.0, 28.0, 26.0, 6.0);
            cr.fill();
            let (r, g, b) = rgb(color);
            cr.set_source_rgb(r, g, b);
            cr.rectangle(9.0, 9.0, 14.0, 14.0);
            cr.set_line_width(1.8);
            cr.stroke();
        }
        _ => {}
    }
    cr.restore();
}

fn draw_line_icon(cr: &Context, icon: Icon) {
    match icon {
        Icon::Wifi => {
            cr.move_to(3.0, 9.0);
            cr.curve_to(8.0, 4.6, 16.0, 4.6, 21.0, 9.0);
            cr.move_to(6.0, 12.0);
            cr.curve_to(9.3, 9.1, 14.7, 9.1, 18.0, 12.0);
            cr.move_to(9.0, 15.0);
            cr.curve_to(10.65, 13.55, 13.35, 13.55, 15.0, 15.0);
            cr.stroke();
            cr.arc(12.0, 18.25, 1.1, 0.0, 2.0 * std::f64::consts::PI);
            cr.fill();
        }
        Icon::Sound => {
            cr.move_to(3.0, 9.0);
            cr.line_to(7.0, 9.0);
            cr.line_to(12.0, 5.0);
            cr.line_to(12.0, 19.0);
            cr.line_to(7.0, 15.0);
            cr.line_to(3.0, 15.0);
            cr.close_path();
            cr.move_to(16.0, 8.0);
            quad_to(cr, 20.0, 12.0, 16.0, 16.0);
            cr.move_to(19.0, 5.0);
            quad_to(cr, 25.0, 12.0, 19.0, 19.0);
            cr.stroke();
        }
        Icon::Battery => {
            rounded_rect(cr, 2.5, 6.5, 16.0, 11.0, 2.0);
            cr.stroke();
            rounded_rect(cr, 5.0, 9.0, 10.5, 6.0, 1.0);
            cr.fill();
            cr.move_to(21.5, 10.0);
            cr.line_to(21.5, 14.0);
            cr.stroke();
        }
        Icon::Bell => {
            cr.move_to(4.5, 17.0);
            cr.line_to(19.5, 17.0);
            cr.line_to(17.8, 14.6);
            cr.line_to(17.8, 10.2);
            cr.curve_to(17.8, 6.9, 15.2, 4.4, 12.0, 4.4);
            cr.curve_to(8.8, 4.4, 6.2, 6.9, 6.2, 10.2);
            cr.line_to(6.2, 14.6);
            cr.close_path();
            cr.move_to(9.9, 20.0);
            cr.curve_to(10.6, 21.6, 13.4, 21.6, 14.1, 20.0);
            cr.stroke();
        }
        Icon::Check => {
            cr.move_to(3.0, 12.0);
            cr.line_to(9.0, 18.0);
            cr.line_to(21.0, 5.0);
            cr.stroke();
        }
        Icon::Warn => {
            cr.move_to(12.0, 2.0);
            cr.line_to(1.0, 21.0);
            cr.line_to(23.0, 21.0);
            cr.close_path();
            cr.move_to(12.0, 9.0);
            cr.line_to(12.0, 14.0);
            cr.move_to(12.0, 17.0);
            cr.line_to(12.0, 17.2);
            cr.stroke();
        }
        Icon::Moon => {
            cr.move_to(19.0, 17.0);
            cr.curve_to(19.0, 9.0, 13.5, 3.5, 8.0, 3.0);
            cr.curve_to(11.0, 7.5, 11.0, 13.5, 8.0, 18.0);
            cr.curve_to(11.5, 20.0, 16.0, 19.5, 19.0, 17.0);
            cr.close_path();
            cr.stroke();
        }
        Icon::Camera => {
            cr.move_to(3.0, 7.0);
            cr.line_to(7.0, 7.0);
            cr.line_to(9.0, 4.0);
            cr.line_to(15.0, 4.0);
            cr.line_to(17.0, 7.0);
            cr.line_to(21.0, 7.0);
            cr.line_to(21.0, 20.0);
            cr.line_to(3.0, 20.0);
            cr.close_path();
            cr.new_sub_path();
            cr.arc(12.0, 13.0, 4.0, 0.0, 2.0 * std::f64::consts::PI);
            cr.stroke();
        }
        Icon::User => {
            cr.new_sub_path();
            cr.arc(12.0, 7.0, 5.0, 0.0, 2.0 * std::f64::consts::PI);
            cr.move_to(3.0, 21.0);
            cr.line_to(3.0, 19.0);
            quad_to(cr, 3.0, 14.0, 12.0, 14.0);
            quad_to(cr, 21.0, 14.0, 21.0, 19.0);
            cr.line_to(21.0, 21.0);
            cr.close_path();
            cr.stroke();
        }
        Icon::Power => {
            cr.move_to(12.0, 2.0);
            cr.line_to(12.0, 12.0);
            cr.stroke();
            cr.arc(
                12.0,
                13.0,
                9.0,
                -std::f64::consts::FRAC_PI_2 + 0.6,
                1.5 * std::f64::consts::PI - 0.6,
            );
            cr.stroke();
        }
        Icon::Search => {
            cr.arc(10.0, 10.0, 7.0, 0.0, 2.0 * std::f64::consts::PI);
            cr.move_to(15.0, 15.0);
            cr.line_to(21.0, 21.0);
            cr.stroke();
        }
        Icon::Home => {
            cr.move_to(2.0, 11.0);
            cr.line_to(12.0, 2.0);
            cr.line_to(22.0, 11.0);
            cr.move_to(5.0, 9.0);
            cr.line_to(5.0, 21.0);
            cr.line_to(10.0, 21.0);
            cr.line_to(10.0, 14.0);
            cr.line_to(14.0, 14.0);
            cr.line_to(14.0, 21.0);
            cr.line_to(19.0, 21.0);
            cr.line_to(19.0, 9.0);
            cr.stroke();
        }
        Icon::Doc => {
            cr.move_to(5.0, 2.0);
            cr.line_to(15.0, 2.0);
            cr.line_to(20.0, 7.0);
            cr.line_to(20.0, 22.0);
            cr.line_to(5.0, 22.0);
            cr.close_path();
            cr.move_to(14.0, 2.0);
            cr.line_to(14.0, 8.0);
            cr.line_to(20.0, 8.0);
            cr.move_to(9.0, 13.0);
            cr.line_to(16.0, 13.0);
            cr.move_to(9.0, 17.0);
            cr.line_to(14.0, 17.0);
            cr.stroke();
        }
        Icon::Folder => {
            cr.move_to(2.0, 7.0);
            quad_to(cr, 2.0, 4.0, 5.0, 4.0);
            cr.line_to(10.0, 4.0);
            cr.line_to(13.0, 7.0);
            cr.line_to(19.0, 7.0);
            quad_to(cr, 22.0, 7.0, 22.0, 10.0);
            cr.line_to(22.0, 18.0);
            quad_to(cr, 22.0, 21.0, 19.0, 21.0);
            cr.line_to(5.0, 21.0);
            quad_to(cr, 2.0, 21.0, 2.0, 18.0);
            cr.close_path();
            cr.stroke();
        }
        Icon::Grid => {
            cr.rectangle(3.0, 3.0, 7.0, 7.0);
            cr.rectangle(14.0, 3.0, 7.0, 7.0);
            cr.rectangle(3.0, 14.0, 7.0, 7.0);
            cr.rectangle(14.0, 14.0, 7.0, 7.0);
            cr.stroke();
        }
        Icon::Remote => {
            cr.rectangle(2.0, 3.0, 20.0, 13.0);
            cr.stroke();
            cr.move_to(12.0, 16.0);
            cr.line_to(12.0, 21.0);
            cr.move_to(7.0, 21.0);
            cr.line_to(17.0, 21.0);
            cr.move_to(6.0, 10.0);
            cr.line_to(18.0, 10.0);
            cr.move_to(14.0, 6.0);
            cr.line_to(18.0, 10.0);
            cr.line_to(14.0, 14.0);
            cr.stroke();
        }
        Icon::Plus => {
            cr.move_to(12.0, 3.0);
            cr.line_to(12.0, 21.0);
            cr.move_to(3.0, 12.0);
            cr.line_to(21.0, 12.0);
            cr.stroke();
        }
        Icon::Screen => {
            cr.rectangle(2.0, 4.0, 20.0, 13.0);
            cr.move_to(12.0, 17.0);
            cr.line_to(12.0, 21.0);
            cr.move_to(7.0, 21.0);
            cr.line_to(17.0, 21.0);
            cr.stroke();
        }
        Icon::Info => {
            cr.arc(12.0, 12.0, 10.0, 0.0, 2.0 * std::f64::consts::PI);
            cr.move_to(12.0, 11.0);
            cr.line_to(12.0, 17.0);
            cr.move_to(12.0, 7.0);
            cr.line_to(12.0, 7.2);
            cr.stroke();
        }
        Icon::Down => {
            cr.move_to(5.0, 9.0);
            cr.line_to(12.0, 16.0);
            cr.line_to(19.0, 9.0);
            cr.stroke();
        }
        Icon::Drive => {
            cr.move_to(2.0, 14.0);
            cr.line_to(22.0, 14.0);
            cr.line_to(22.0, 20.0);
            cr.line_to(2.0, 20.0);
            cr.close_path();
            cr.move_to(2.0, 14.0);
            cr.line_to(6.0, 4.0);
            cr.line_to(18.0, 4.0);
            cr.line_to(22.0, 14.0);
            cr.move_to(6.0, 17.0);
            cr.line_to(7.0, 17.0);
            cr.move_to(9.0, 17.0);
            cr.line_to(10.0, 17.0);
            cr.stroke();
        }
        Icon::Copy => {
            cr.rectangle(8.0, 8.0, 13.0, 13.0);
            cr.move_to(4.0, 16.0);
            cr.line_to(3.0, 16.0);
            cr.line_to(3.0, 3.0);
            cr.line_to(16.0, 3.0);
            cr.line_to(16.0, 4.0);
            cr.stroke();
        }
        Icon::List => {
            cr.move_to(3.0, 5.0);
            cr.line_to(4.0, 5.0);
            cr.move_to(8.0, 5.0);
            cr.line_to(21.0, 5.0);
            cr.move_to(3.0, 12.0);
            cr.line_to(4.0, 12.0);
            cr.move_to(8.0, 12.0);
            cr.line_to(21.0, 12.0);
            cr.move_to(3.0, 19.0);
            cr.line_to(4.0, 19.0);
            cr.move_to(8.0, 19.0);
            cr.line_to(21.0, 19.0);
            cr.stroke();
        }
        Icon::Sort => {
            cr.move_to(6.0, 3.0);
            cr.line_to(6.0, 21.0);
            cr.move_to(2.0, 17.0);
            cr.line_to(6.0, 21.0);
            cr.line_to(10.0, 17.0);
            cr.move_to(13.0, 4.0);
            cr.line_to(22.0, 4.0);
            cr.move_to(13.0, 10.0);
            cr.line_to(19.0, 10.0);
            cr.move_to(13.0, 16.0);
            cr.line_to(16.0, 16.0);
            cr.stroke();
        }
        _ => {}
    }
}
