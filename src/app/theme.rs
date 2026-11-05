//! Palette, geometry constants and small shared painting helpers.

use super::*;

// ArtCraft-inspired: near-black surfaces, hairline strokes.
pub(crate) const C_BG: Color32 = Color32::from_rgb(10, 10, 11);

pub(crate) const C_CARD: Color32 = Color32::from_rgb(13, 13, 15);

pub(crate) const C_CARD_HOVER: Color32 = Color32::from_rgb(20, 20, 23);

pub(crate) const C_BORDER: Color32 = Color32::from_rgb(34, 34, 39);

pub(crate) const C_BORDER_HOVER: Color32 = Color32::from_rgb(66, 66, 74);

pub(crate) const C_TEXT: Color32 = Color32::from_rgb(238, 238, 240);

pub(crate) const C_DIM: Color32 = Color32::from_rgb(131, 131, 139);

pub(crate) const C_GREEN: Color32 = Color32::from_rgb(63, 185, 80);

pub(crate) const C_AMBER: Color32 = Color32::from_rgb(210, 153, 34);

pub(crate) const C_RED: Color32 = Color32::from_rgb(248, 81, 73);

pub(crate) const C_BLUE: Color32 = Color32::from_rgb(88, 166, 255);

pub(crate) const CARD_W: f32 = 292.0;

pub(crate) const PREVIEW_H: f32 = 128.0;

pub(crate) const CARD_H: f32 = PREVIEW_H + 180.0;

pub(crate) const GAP: f32 = 14.0;

/// Dialog width that also fits small windows.
pub(crate) fn dialog_w(ctx: &egui::Context, want: f32) -> f32 {
    want.min((ctx.screen_rect().width() - 24.0).max(280.0))
}

/// Scroll-area height inside dialogs, clamped to the window height.
pub(crate) fn dialog_scroll_h(ctx: &egui::Context, want: f32) -> f32 {
    want.min((ctx.screen_rect().height() - 190.0).max(150.0))
}

/// User triage status of a repository (cfg key → UI label/color).
pub(crate) fn status_label(key: &str) -> &'static str {
    match key {
        "work" => "В работе",
        "done" => "Готово",
        "dead" => "Брошено",
        _ => "",
    }
}

pub(crate) fn status_color(key: &str) -> Color32 {
    match key {
        "work" => C_BLUE,
        "done" => C_GREEN,
        _ => Color32::from_rgb(150, 96, 84),
    }
}

pub(crate) fn initials(name: &str) -> String {
    let mut parts: Vec<char> = Vec::new();
    for word in name.split(|c: char| !c.is_alphanumeric()) {
        if let Some(c) = word.chars().next() {
            parts.push(c.to_uppercase().next().unwrap_or(c));
        }
        if parts.len() >= 2 {
            break;
        }
    }
    if parts.is_empty() {
        return "?".to_string();
    }
    parts.into_iter().collect()
}

pub(crate) fn palette_color(name: &str) -> Color32 {
    const PAL: [(u8, u8, u8); 8] = [
        (33, 43, 58),
        (46, 38, 58),
        (34, 52, 44),
        (56, 45, 33),
        (52, 36, 44),
        (32, 50, 56),
        (44, 44, 54),
        (58, 40, 36),
    ];
    let mut h: u32 = 5381;
    for b in name.bytes() {
        h = h.wrapping_mul(33).wrapping_add(b as u32);
    }
    let (r, g, b) = PAL[(h as usize) % PAL.len()];
    Color32::from_rgb(r, g, b)
}

pub(crate) fn lang_color(lang: &str, kind: Kind) -> Color32 {
    match lang {
        "JavaScript" => Color32::from_rgb(241, 224, 90),
        "TypeScript" => Color32::from_rgb(49, 120, 198),
        "HTML" | "HTML / JS" => Color32::from_rgb(227, 76, 38),
        "CSS" => Color32::from_rgb(86, 61, 124),
        "Python" => Color32::from_rgb(53, 114, 165),
        "Rust" => Color32::from_rgb(222, 165, 132),
        "Go" => Color32::from_rgb(0, 173, 216),
        "Node.js" => Color32::from_rgb(95, 160, 78),
        "Vue" => Color32::from_rgb(65, 184, 131),
        "Svelte" => Color32::from_rgb(255, 62, 0),
        _ => match kind {
            Kind::Node => Color32::from_rgb(95, 160, 78),
            Kind::Deno => Color32::from_rgb(160, 160, 160),
            Kind::Bun => Color32::from_rgb(242, 201, 160),
            Kind::Static => Color32::from_rgb(227, 76, 38),
            Kind::Python => Color32::from_rgb(53, 114, 165),
            Kind::Php => Color32::from_rgb(119, 123, 180),
            Kind::Ruby => Color32::from_rgb(204, 52, 45),
            Kind::Rust => Color32::from_rgb(222, 165, 132),
            Kind::Go => Color32::from_rgb(0, 173, 216),
            Kind::DotNet => Color32::from_rgb(147, 112, 219),
            _ => Color32::from_rgb(130, 135, 145),
        },
    }
}

/// Crop-to-fill UVs. Vertically anchored to the TOP so screenshots
/// show the page header instead of the middle.
pub(crate) fn cover_uv(tex: Vec2, target: Vec2) -> Rect {
    if tex.x <= 0.0 || tex.y <= 0.0 || target.y <= 0.0 {
        return Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
    }
    let ta = tex.x / tex.y;
    let ra = target.x / target.y;
    if ta > ra {
        let w = ra / ta;
        let x0 = (1.0 - w) / 2.0;
        Rect::from_min_max(Pos2::new(x0, 0.0), Pos2::new(x0 + w, 1.0))
    } else {
        let h = ta / ra;
        Rect::from_min_max(Pos2::new(0.0, 0.0), Pos2::new(1.0, h))
    }
}

pub(crate) fn fit(painter: &egui::Painter, text: &str, font: &FontId, max_w: f32) -> String {
    let g = painter.layout_no_wrap(text.to_string(), font.clone(), C_TEXT);
    if g.size().x <= max_w {
        return text.to_string();
    }
    let mut s = text.to_string();
    while !s.is_empty() {
        s.pop();
        let cand = format!("{s}…");
        let g = painter.layout_no_wrap(cand.clone(), font.clone(), C_TEXT);
        if g.size().x <= max_w {
            return cand;
        }
    }
    "…".to_string()
}

// ---------------------------------------------------------------------------
// Misc free helpers
// ---------------------------------------------------------------------------

pub(crate) fn setup_style(ctx: &egui::Context) {
    // ArtCraft-inspired theme: near-black, hairlines, square corners.
    let mut v = egui::Visuals::dark();
    v.panel_fill = C_BG;
    v.window_fill = Color32::from_rgb(15, 15, 17);
    v.extreme_bg_color = Color32::from_rgb(8, 8, 9);
    v.faint_bg_color = Color32::from_rgb(20, 20, 23);
    v.code_bg_color = Color32::from_rgb(20, 20, 23);
    v.hyperlink_color = C_BLUE;
    v.selection.bg_fill = Color32::from_rgb(38, 58, 96);
    v.selection.stroke = Stroke::new(1.0_f32, C_TEXT);
    let r = Rounding::same(2.0);
    v.widgets.noninteractive.rounding = r;
    v.widgets.inactive.rounding = r;
    v.widgets.hovered.rounding = r;
    v.widgets.active.rounding = r;
    v.widgets.open.rounding = r;
    v.widgets.noninteractive.bg_fill = Color32::from_rgb(15, 15, 17);
    v.widgets.noninteractive.weak_bg_fill = Color32::from_rgb(15, 15, 17);
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, C_BORDER);
    v.widgets.inactive.bg_fill = Color32::from_rgb(18, 18, 20);
    v.widgets.inactive.weak_bg_fill = Color32::from_rgb(18, 18, 20);
    v.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, C_BORDER);
    v.widgets.hovered.bg_fill = Color32::from_rgb(31, 31, 35);
    v.widgets.hovered.weak_bg_fill = Color32::from_rgb(31, 31, 35);
    v.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, C_BORDER_HOVER);
    v.widgets.active.bg_fill = Color32::from_rgb(40, 40, 45);
    v.widgets.active.weak_bg_fill = Color32::from_rgb(40, 40, 45);
    v.widgets.active.bg_stroke = Stroke::new(1.0_f32, C_BORDER_HOVER);
    v.widgets.open.bg_fill = Color32::from_rgb(31, 31, 35);
    v.widgets.open.weak_bg_fill = Color32::from_rgb(31, 31, 35);
    v.widgets.open.bg_stroke = Stroke::new(1.0_f32, C_BORDER_HOVER);
    v.window_rounding = Rounding::same(3.0);
    v.menu_rounding = Rounding::same(3.0);
    v.window_stroke = Stroke::new(1.0_f32, C_BORDER);
    ctx.set_visuals(v);

    let mut style = (*ctx.style()).clone();
    style
        .text_styles
        .insert(egui::TextStyle::Body, FontId::proportional(14.0));
    style
        .text_styles
        .insert(egui::TextStyle::Button, FontId::proportional(13.5));
    style
        .text_styles
        .insert(egui::TextStyle::Small, FontId::proportional(12.0));
    style
        .text_styles
        .insert(egui::TextStyle::Monospace, FontId::monospace(12.5));
    style
        .text_styles
        .insert(egui::TextStyle::Heading, FontId::proportional(18.0));
    style.spacing.item_spacing = Vec2::new(8.0, 6.0);
    style.spacing.button_padding = Vec2::new(10.0, 5.0);
    style.spacing.menu_margin = egui::Margin::same(6 as _);
    ctx.set_style(style);
}
