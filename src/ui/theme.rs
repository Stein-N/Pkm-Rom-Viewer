//! Colors, spacing and small shared widgets.

use eframe::egui::{self, Color32, CornerRadius, Margin, Stroke, StrokeKind, Ui, vec2};

// Neutral grays with the red of the Poké Ball for what is chosen or matters
// most. Problems are amber, so that they differ from it.
pub const BG: Color32 = Color32::from_rgb(0x12, 0x13, 0x16);
pub const PANEL: Color32 = Color32::from_rgb(0x1A, 0x1B, 0x1F);
pub const CARD: Color32 = Color32::from_rgb(0x24, 0x25, 0x2B);
pub const HOVER: Color32 = Color32::from_rgb(0x2F, 0x31, 0x38);
pub const LINE: Color32 = Color32::from_rgb(0x2E, 0x2F, 0x36);
pub const TEXT: Color32 = Color32::from_rgb(0xE6, 0xE6, 0xEA);
pub const MUTED: Color32 = Color32::from_rgb(0x9C, 0x9D, 0xA8);
/// Lines and marks
pub const ACCENT: Color32 = Color32::from_rgb(0xF0, 0x52, 0x5C);
/// Main buttons, dark enough for white text
pub const ACCENT_FILL: Color32 = Color32::from_rgb(0xCF, 0x2A, 0x38);
/// Background of what is selected
pub const ACCENT_DIM: Color32 = Color32::from_rgb(0x55, 0x26, 0x2D);
pub const ERROR: Color32 = Color32::from_rgb(0xFF, 0xB8, 0x5C);

pub const RADIUS: CornerRadius = CornerRadius::same(6);

/// Bold letters for headings
pub fn bold(size: f32) -> egui::FontId {
    egui::FontId::new(size, egui::FontFamily::Name("bold".into()))
}

/// The font of Windows, or what egui brings along where it is missing
fn fonts() -> egui::FontDefinitions {
    let mut fonts = egui::FontDefinitions::default();
    let mut default = fonts.families.get(&egui::FontFamily::Proportional).cloned().unwrap_or_default();
    let folder = std::env::var_os("SystemRoot").map(|r| std::path::PathBuf::from(r).join("Fonts"));
    let mut load = |file: &str| {
        let data = folder.as_ref().and_then(|f| std::fs::read(f.join(file)).ok())?;
        fonts.font_data.insert(file.to_owned(), std::sync::Arc::new(egui::FontData::from_owned(data)));
        Some(file.to_owned())
    };
    // Signs such as those for male and female
    default.extend(load("seguisym.ttf"));
    let mut families = Vec::new();
    let mut add = |family: egui::FontFamily, file: &str| {
        let mut list = default.clone();
        list.splice(0..0, load(file));
        families.push((family, list));
    };
    add(egui::FontFamily::Proportional, "segoeui.ttf");
    add(egui::FontFamily::Name("bold".into()), "seguisb.ttf");
    fonts.families.extend(families);
    fonts
}

pub fn apply(ctx: &egui::Context) {
    ctx.set_theme(egui::Theme::Dark);
    ctx.set_fonts(fonts());
    ctx.all_styles_mut(|s| {
        s.spacing.item_spacing = vec2(8.0, 6.0);
        s.spacing.button_padding = vec2(10.0, 5.0);
        s.spacing.interact_size.y = 28.0;
        s.spacing.slider_width = 120.0;
        s.interaction.selectable_labels = false;
        let v = &mut s.visuals;
        v.dark_mode = true;
        v.panel_fill = PANEL;
        v.window_fill = CARD;
        v.window_stroke = Stroke::new(1.0, LINE);
        v.extreme_bg_color = BG;
        v.faint_bg_color = CARD;
        v.override_text_color = None;
        v.selection.bg_fill = ACCENT_DIM;
        v.selection.stroke = Stroke::new(1.0, ACCENT);
        v.hyperlink_color = ACCENT;
        v.window_corner_radius = CornerRadius::same(10);
        v.menu_corner_radius = CornerRadius::same(8);
        let w = &mut v.widgets;
        for (state, fill, text) in [
            (&mut w.noninteractive, PANEL, TEXT),
            (&mut w.inactive, CARD, TEXT),
            (&mut w.hovered, HOVER, Color32::WHITE),
            (&mut w.active, ACCENT_DIM, Color32::WHITE),
            (&mut w.open, HOVER, Color32::WHITE),
        ] {
            state.bg_fill = fill;
            state.weak_bg_fill = fill;
            state.fg_stroke = Stroke::new(1.0, text);
            state.bg_stroke = Stroke::NONE;
            state.corner_radius = RADIUS;
            state.expansion = 0.0;
        }
        w.noninteractive.bg_stroke = Stroke::new(1.0, LINE);
    });
}

pub fn panel(fill: Color32, margin: i8) -> egui::Frame {
    egui::Frame::new().fill(fill).inner_margin(Margin::same(margin))
}

pub fn card() -> egui::Frame {
    egui::Frame::new().fill(CARD).corner_radius(CornerRadius::same(10)).inner_margin(Margin::same(12))
}

/// Floating toolbar on top of the viewport.
pub fn overlay() -> egui::Frame {
    egui::Frame::new()
        .fill(Color32::from_rgba_unmultiplied(0x1A, 0x1B, 0x1F, 0xEC))
        .stroke(Stroke::new(1.0, LINE))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::symmetric(10, 7))
}

pub fn muted(text: impl Into<String>) -> egui::RichText {
    egui::RichText::new(text).color(MUTED).size(12.0)
}

pub fn heading(text: impl Into<String>) -> egui::RichText {
    egui::RichText::new(text).font(bold(11.0)).color(MUTED)
}

/// Name of what is shown, on top of a panel or window
pub fn title(text: impl Into<String>) -> egui::RichText {
    egui::RichText::new(text).font(bold(17.0)).color(Color32::WHITE)
}

/// The button for what one most likely came for
pub fn primary(text: impl Into<String>) -> egui::Button<'static> {
    let text = egui::RichText::new(text).font(bold(13.5)).color(Color32::WHITE);
    // Wide buttons would put the text at the left.
    egui::Button::new((egui::Atom::grow(), text, egui::Atom::grow())).gap(0.0).fill(ACCENT_FILL)
}

/// Equal-width segmented control. Returns true when the value changed.
pub fn segmented<T: PartialEq + Copy>(ui: &mut Ui, value: &mut T, options: &[(T, String)]) -> bool {
    let before = *value;
    let size = vec2(ui.available_width(), 32.0);
    let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
    ui.painter().rect_filled(rect, RADIUS, BG);
    let w = rect.width() / options.len() as f32;
    for (i, (v, label)) in options.iter().enumerate() {
        let r = egui::Rect::from_min_size(rect.min + vec2(w * i as f32, 0.0), vec2(w, rect.height())).shrink(3.0);
        let resp = ui.interact(r, ui.scope_id().with(("segment", i, label.as_str())), egui::Sense::click());
        resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, true, *v == *value, label));
        if resp.clicked() {
            *value = *v;
        }
        let on = *v == *value;
        if on || resp.hovered() {
            ui.painter().rect_filled(r, CornerRadius::same(5), if on { HOVER } else { CARD });
        }
        if on {
            let line = egui::Rect::from_center_size(r.center_bottom() - vec2(0.0, 1.0), vec2((r.width() - 16.0).min(36.0), 2.0));
            ui.painter().rect_filled(line, 1.0, ACCENT);
        }
        let color = if on { Color32::WHITE } else { MUTED };
        ui.painter().text(r.center(), egui::Align2::CENTER_CENTER, label, egui::FontId::proportional(12.5), color);
    }
    *value != before
}

/// Compact on/off button.
pub fn toggle(ui: &mut Ui, on: &mut bool, label: &str) -> egui::Response {
    let text = egui::RichText::new(label).size(12.5).color(if *on { Color32::WHITE } else { MUTED });
    let mut r = ui.add(egui::Button::new(text).fill(if *on { ACCENT_DIM } else { Color32::TRANSPARENT }));
    if r.clicked() {
        *on = !*on;
        r.mark_changed();
    }
    r
}

/// Play or pause button with a drawn icon, independent of font coverage.
pub fn play_button(ui: &mut Ui, playing: bool, size: egui::Vec2) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(size, egui::Sense::click());
    let label = if playing { "Pause" } else { "Abspielen" };
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
    let fill = if resp.hovered() { ACCENT } else { ACCENT_FILL };
    ui.painter().rect_filled(rect, RADIUS, fill);
    let (c, r) = (rect.center(), rect.height() * 0.24);
    if playing {
        for x in [-0.62, 0.62] {
            let bar = egui::Rect::from_center_size(c + vec2(x * r, 0.0), vec2(r * 0.65, r * 2.0));
            ui.painter().rect_filled(bar, 1.0, Color32::WHITE);
        }
    } else {
        let points = vec![c + vec2(-0.7 * r, -r), c + vec2(r, 0.0), c + vec2(-0.7 * r, r)];
        ui.painter().add(egui::Shape::convex_polygon(points, Color32::WHITE, Stroke::NONE));
    }
    resp.on_hover_text(format!("{label} (Leertaste)"))
}

/// List heading that folds and unfolds a group.
pub fn group_row(ui: &mut Ui, open: bool, label: &str, count: usize, indent: f32) -> egui::Response {
    let resp = row(ui, false, label, &count.to_string(), indent);
    let c = egui::pos2(resp.rect.left() + 11.0, resp.rect.center().y);
    let points = if open {
        vec![c + vec2(-4.0, -2.0), c + vec2(4.0, -2.0), c + vec2(0.0, 3.0)]
    } else {
        vec![c + vec2(-2.0, -4.0), c + vec2(3.0, 0.0), c + vec2(-2.0, 4.0)]
    };
    ui.painter().add(egui::Shape::convex_polygon(points, MUTED, Stroke::NONE));
    resp
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Mark {
    None,
    Some,
    All,
}

/// Checkbox on top of a list row, `x` points from its left edge.
pub fn row_mark(ui: &Ui, row: &egui::Response, x: f32, mark: Mark, label: &str) -> egui::Response {
    let center = egui::pos2(row.rect.left() + x, row.rect.center().y);
    // The whole height counts, so that near misses do not open the row.
    let hit = egui::Rect::from_center_size(center, vec2(22.0, row.rect.height()));
    let resp = ui.interact(hit, row.id.with("mark"), egui::Sense::click());
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, true, mark == Mark::All, label));
    let rect = egui::Rect::from_center_size(center, vec2(14.0, 14.0));
    let (fill, line) = match (mark, resp.hovered()) {
        (Mark::None, false) => (BG, MUTED.gamma_multiply(0.6)),
        (Mark::None, true) => (BG, ACCENT),
        _ => (ACCENT, ACCENT),
    };
    ui.painter().rect(rect, CornerRadius::same(3), fill, Stroke::new(1.0, line), StrokeKind::Inside);
    let pen = Stroke::new(2.0, BG);
    match mark {
        Mark::None => {}
        Mark::Some => {
            ui.painter().line_segment([center - vec2(3.5, 0.0), center + vec2(3.5, 0.0)], pen);
        }
        Mark::All => {
            let tick = vec![center + vec2(-3.5, 0.0), center + vec2(-1.0, 3.0), center + vec2(4.0, -3.0)];
            ui.painter().add(egui::Shape::line(tick, pen));
        }
    }
    resp
}

/// Full-width selectable list row with right-aligned detail text.
pub fn row(ui: &mut Ui, selected: bool, label: &str, detail: &str, indent: f32) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 26.0), egui::Sense::click());
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::ListBoxOption, true, selected, label));
    if selected || resp.hovered() {
        ui.painter().rect_filled(rect, CornerRadius::same(5), if selected { ACCENT_DIM } else { CARD });
    }
    if selected {
        let mark = egui::Rect::from_min_size(rect.min + vec2(0.0, 5.0), vec2(3.0, rect.height() - 10.0));
        ui.painter().rect_filled(mark, 1.5, ACCENT);
    }
    let font = egui::FontId::proportional(13.0);
    let mut right = rect.right() - 8.0;
    if !detail.is_empty() {
        let r = ui.painter().text(
            egui::pos2(right, rect.center().y),
            egui::Align2::RIGHT_CENTER,
            detail,
            egui::FontId::proportional(11.0),
            MUTED,
        );
        right = r.left() - 6.0;
    }
    let left = rect.left() + 8.0 + indent;
    let color = if selected { Color32::WHITE } else { TEXT };
    let mut job = egui::text::LayoutJob::simple_singleline(label.to_owned(), font, color);
    job.wrap = egui::text::TextWrapping::truncate_at_width((right - left).max(10.0));
    let galley = ui.painter().layout_job(job);
    ui.painter().galley(egui::pos2(left, rect.center().y - galley.size().y / 2.0), galley, color);
    resp
}

/// Checkerboard behind transparent images.
/// Shows where a picture is transparent. Neither black outlines nor white
/// areas may disappear in it.
pub fn checkerboard(painter: &egui::Painter, rect: egui::Rect) {
    painter.rect_filled(rect, 0.0, Color32::from_gray(92));
    let clip = rect.intersect(painter.clip_rect());
    let s = 12.0;
    let (x0, x1) = (((clip.left() - rect.left()) / s) as i32, ((clip.right() - rect.left()) / s).ceil() as i32);
    let (y0, y1) = (((clip.top() - rect.top()) / s) as i32, ((clip.bottom() - rect.top()) / s).ceil() as i32);
    for y in y0..y1 {
        for x in x0..x1 {
            if (x + y) % 2 == 0 {
                let r = egui::Rect::from_min_size(rect.min + vec2(x as f32 * s, y as f32 * s), vec2(s, s));
                painter.rect_filled(r.intersect(rect), 0.0, Color32::from_gray(108));
            }
        }
    }
}

pub fn outline(painter: &egui::Painter, rect: egui::Rect, on: bool) {
    let color = if on { ACCENT } else { LINE };
    painter.rect_stroke(rect, 4.0, Stroke::new(if on { 2.0 } else { 1.0 }, color), StrokeKind::Outside);
}
