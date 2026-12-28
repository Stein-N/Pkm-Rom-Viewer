//! Values, maps, texts and scripts of a game: list of the tables at the left,
//! rows in the middle, the chosen record with links to others at the right.

use super::map_view::MapView;
use super::pictures::Pictures;
use super::theme;
use eframe::egui::{self, Align2, Color32, FontId, Rect, RichText, Sense, Ui, pos2, vec2};
use pkm_rom_viewer::gamedata::table::{self, Table};
use pkm_rom_viewer::gamedata::{ASSETS, Dataset, Record, TABLES, words};
use pkm_rom_viewer::library::{Kind, Source};
use serde_json::Value;
use std::cmp::Ordering;
use std::collections::HashMap;
use std::sync::Arc;

const ROW: f32 = 26.0;
/// Fields whose words belong to the format and not to the game
const TEXTS: [&str; 16] = [
    "name", "german", "text", "description", "inner_name", "scene", "model", "motion", "movement", "music_name", "shape", "script_name", "shop_name",
    "speaker", "place", "part",
];

pub enum Action {
    /// Show the picture or play the sound with this path.
    Open(String),
    /// Write one table, or all, as JSON files.
    Export(Option<&'static str>),
}

/// Where a click leads
pub enum Go {
    Record(String),
    Asset(String),
    /// A field of a map
    Place(String, f32, f32),
}

#[derive(Clone, Default, PartialEq)]
struct Place {
    table: &'static str,
    selected: Option<String>,
    /// The record fills the middle in place of the table.
    page: bool,
}

#[derive(Default)]
pub struct DataView {
    data: Option<Arc<Dataset>>,
    /// Names of the pictures and sounds by their path
    assets: HashMap<String, String>,
    pictures: Pictures,
    at: Place,
    back: Vec<Place>,
    search: String,
    /// Number of matches of each table
    hits: HashMap<&'static str, usize>,
    tables: HashMap<&'static str, Table>,
    /// Rows of the table in the order they are shown
    shown: Vec<usize>,
    sort: Option<(usize, bool)>,
    dirty: bool,
    reveal: bool,
    /// Language of the texts other than the one of the records
    language: Option<usize>,
    /// Who refers to the selected record
    users: Vec<String>,
    map: MapView,
}

impl DataView {
    pub fn clear(&mut self) {
        *self = Self::default();
    }

    /// Whether pictures are still being read
    pub fn is_loading(&mut self, ctx: &egui::Context) -> bool {
        self.pictures.receive(ctx)
    }

    /// The data and pictures, for other views
    pub fn shared(&mut self) -> Option<(&Arc<Dataset>, &mut Pictures)> {
        Some((self.data.as_ref()?, &mut self.pictures))
    }

    pub fn is_loaded(&self) -> bool {
        self.data.is_some()
    }

    pub fn set(&mut self, data: Arc<Dataset>, source: &dyn Source) {
        self.clear();
        self.assets = source.assets().iter().map(|a| (a.path.clone(), a.name.clone())).collect();
        self.pictures.set(source.assets().iter().enumerate().filter(|(_, a)| a.kind == Kind::Texture).map(|(i, a)| (a.path.clone(), i)));
        self.at.table = data.tables().next().map_or(TABLES[0].0, |t| t.0);
        self.data = Some(data);
        self.dirty = true;
    }

    /// Selects something on the map, e.g. `warps/0`.
    pub fn focus(&mut self, what: &str) {
        self.map.select(what);
    }

    /// Shows a table by its id, or a record by id or name.
    pub fn find(&mut self, what: &str) {
        let Some(d) = self.data.clone() else { return };
        if let Some(t) = TABLES.iter().find(|t| t.0 == what || t.1.eq_ignore_ascii_case(what)) {
            self.show_table(t.0);
        } else if let Some(r) = d.get(what).or_else(|| d.search(None, what).first().copied()) {
            self.open(&r.id.clone());
        }
    }

    fn show_table(&mut self, table: &'static str) {
        if self.at.table != table {
            self.sort = None;
        }
        self.at = Place { table, selected: None, page: false };
        self.dirty = true;
    }

    /// Goes to a record and remembers where that was asked for.
    pub fn open(&mut self, id: &str) {
        let Some(d) = self.data.clone() else { return };
        let Some((table, ..)) = d.tables().find(|t| t.2.iter().any(|r| r.id == id)) else { return };
        let to = Place { table, selected: Some(id.to_owned()), page: ["maps", "scripts"].contains(&table) };
        if to == self.at {
            return;
        }
        let from = std::mem::replace(&mut self.at, to);
        if from.selected.is_some() || from.table != table {
            self.back.push(from);
        }
        self.arrive();
    }

    fn arrive(&mut self) {
        (self.dirty, self.reveal) = (true, true);
        let (Some(d), Some(id)) = (&self.data, &self.at.selected) else { return };
        self.users = d.users(id).iter().map(|r| r.id.clone()).collect();
        if self.at.table == "maps" {
            self.map.show_map(id);
        }
    }

    pub fn go(&mut self, to: Go) -> Option<Action> {
        match to {
            Go::Record(id) => self.open(&id),
            Go::Asset(path) => return Some(Action::Open(path)),
            Go::Place(map, x, y) => {
                self.open(&map);
                self.map.visit(x, y);
            }
        }
        None
    }

    fn refresh(&mut self) {
        self.dirty = false;
        let Some(d) = &self.data else { return };
        let table = self.at.table;
        self.hits = d.tables().map(|t| (t.0, if self.search.trim().is_empty() { t.2.len() } else { d.find(t.0, &self.search).len() })).collect();
        self.shown = d.find(table, &self.search).into_iter().map(|f| f.0).collect();
        // The words may also occur in the chosen language.
        let other = self.language.and_then(|l| d.languages.get(l)?.ready());
        if let Some(texts) = other.filter(|_| !self.search.trim().is_empty()) {
            let words: Vec<String> = self.search.to_lowercase().split_whitespace().map(str::to_owned).collect();
            let fits = |r: &Record| texts.get(&r.id).map(|t| t.to_lowercase()).is_some_and(|t| words.iter().all(|w| t.contains(w)));
            let found: Vec<usize> = d.table("texts").iter().enumerate().filter(|(_, r)| fits(r)).map(|(i, _)| i).collect();
            if table == "texts" {
                self.shown.extend(found);
                self.shown.sort_unstable();
                self.shown.dedup();
                self.hits.insert("texts", self.shown.len());
            } else {
                self.hits.entry("texts").and_modify(|n| *n = (*n).max(found.len()));
            }
        }
        let rows = &self.tables.entry(table).or_insert_with(|| d.rows(table)).rows;
        if let Some((column, up)) = self.sort {
            self.shown.sort_by(|a, b| {
                let order = compare(&rows[*a][column], &rows[*b][column]);
                if up { order } else { order.reverse() }
            });
        }
    }

    /// The tables and the search, in the panel at the left
    pub fn show_list(&mut self, ui: &mut Ui) -> Option<Action> {
        let Some(d) = self.data.clone() else {
            ui.add_space(20.0);
            ui.vertical_centered(|ui| ui.spinner());
            return None;
        };
        let edit = egui::TextEdit::singleline(&mut self.search)
            .hint_text("In allen Daten suchen …")
            .desired_width(f32::INFINITY)
            .margin(egui::Margin::symmetric(10, 7));
        if ui.add(edit).changed() {
            self.dirty = true;
            self.at.page = false;
        }
        ui.add_space(2.0);
        if !d.languages.is_empty() {
            self.choose_language(ui, &d);
        }
        let mut action = None;
        let frame = egui::Frame::new().inner_margin(egui::Margin { top: 10, ..Default::default() });
        egui::Panel::bottom("data_export").show_separator_line(false).frame(frame).show(ui, |ui| {
            let button = theme::primary("Alle Daten exportieren").min_size(vec2(ui.available_width(), 30.0));
            if ui.add(button).on_hover_text("Schreibt jede Tabelle und jede Karte als JSON-Datei in den Export-Ordner").clicked() {
                action = Some(Action::Export(None));
            }
        });
        if self.dirty {
            self.refresh();
        }
        // With many tables the notes would end up below the button.
        egui::ScrollArea::vertical().id_salt("data_tables").auto_shrink(false).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            for (id, title, list) in d.tables() {
                let hits = self.hits.get(id).copied().unwrap_or(0);
                let count = if hits == list.len() { hits.to_string() } else { format!("{hits} von {}", list.len()) };
                if theme::row(ui, id == self.at.table, title, &count, 0.0).clicked() {
                    self.show_table(id);
                }
            }
            if !d.notes.is_empty() {
                ui.add_space(14.0);
                ui.spacing_mut().item_spacing.y = 4.0;
                d.notes.iter().for_each(|n| _ = ui.label(theme::muted(n)));
            }
        });
        action
    }

    /// Language of the texts. Another one is read in the background.
    fn choose_language(&mut self, ui: &mut Ui, d: &Arc<Dataset>) {
        let name = |l: Option<usize>| l.and_then(|l| d.languages.get(l)).map_or("Deutsch", |l| l.name);
        let before = self.language;
        ui.horizontal(|ui| {
            ui.label(theme::muted("Texte"));
            egui::ComboBox::from_id_salt("language").width(ui.available_width() - 8.0).selected_text(name(before)).show_ui(ui, |ui| {
                ui.selectable_value(&mut self.language, None, name(None));
                (0..d.languages.len()).for_each(|l| _ = ui.selectable_value(&mut self.language, Some(l), name(Some(l))));
            });
        });
        let Some(l) = self.language else {
            self.dirty |= before.is_some();
            return;
        };
        if d.languages[l].ready().is_none() {
            ui.label(theme::muted("Die Texte werden gelesen …"));
            if before != self.language {
                let (d, ctx) = (d.clone(), ui.ctx().clone());
                rayon::spawn(move || {
                    d.languages[l].texts();
                    ctx.request_repaint();
                });
            }
            self.dirty = true;
        } else {
            self.dirty |= before != self.language;
        }
    }

    /// A text in the chosen language, once that is there
    fn text<'a>(&self, d: &'a Dataset, id: &str) -> Option<&'a str> {
        text_in(d, self.language, id)
    }

    /// The table, a map or a script
    pub fn show(&mut self, ui: &mut Ui, source: &Arc<dyn Source>) -> Option<Action> {
        let d = self.data.clone()?;
        if self.dirty {
            self.refresh();
        }
        let mut action = None;
        let record = self.at.selected.as_ref().and_then(|id| d.get(id)).filter(|_| self.at.page);
        let table = TABLES.iter().find(|t| t.0 == self.at.table).map_or("", |t| t.1);
        let line = egui::Stroke::new(1.0, theme::LINE);
        let bar = theme::panel(theme::PANEL, 0).inner_margin(egui::Margin::symmetric(12, 0)).stroke(line);
        let mut back = ui.input(|i| i.pointer.button_clicked(egui::PointerButton::Extra1));
        let mut close = false;
        egui::Panel::top("data_bar").exact_size(44.0).show_separator_line(false).frame(bar).show(ui, |ui| {
            ui.horizontal_centered(|ui| {
                back |= ui.add_enabled(!self.back.is_empty(), egui::Button::new("Zurück")).on_hover_text("Dorthin, wo du zuletzt warst").clicked();
                match record {
                    Some(r) => {
                        close = ui.add(egui::Button::new(table)).on_hover_text("Zur Tabelle").clicked();
                        ui.label(RichText::new(&r.name).font(theme::bold(15.0)).color(Color32::WHITE));
                    }
                    None => {
                        ui.label(RichText::new(table).font(theme::bold(15.0)).color(Color32::WHITE));
                        ui.label(theme::muted(format!("{} Einträge", self.shown.len())));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let hint = "Schreibt diese Tabelle als JSON in den Export-Ordner";
                            if ui.button("Tabelle exportieren").on_hover_text(hint).clicked() {
                                action = Some(Action::Export(Some(self.at.table)));
                            }
                        });
                    }
                }
            });
        });
        let mut to = None;
        match record {
            Some(r) if self.at.table == "maps" => to = self.map.show(ui, &d, r, &mut self.pictures, source),
            Some(r) => self.script(ui, &d, r, &mut to),
            None => self.show_rows(ui),
        }
        if close {
            self.back.push(self.at.clone());
            self.at.page = false;
            self.reveal = true;
        } else if back && let Some(p) = self.back.pop() {
            self.at = p;
            self.arrive();
        }
        action.or_else(|| self.go(to?))
    }

    fn show_rows(&mut self, ui: &mut Ui) {
        let Some(d) = self.data.clone() else { return };
        let Some(t) = self.tables.get(self.at.table) else { return };
        let list = d.table(self.at.table);
        let (language, translated) = (self.language, self.language.is_some() && self.at.table == "texts");
        let mut widths: Vec<f32> = t.columns.iter().map(|c| c.width).collect();
        let spare = ui.available_width() - 24.0 - widths.iter().sum::<f32>();
        if let Some(w) = widths.last_mut() {
            *w += spare.max(0.0);
        }
        let total = widths.iter().sum::<f32>() + 16.0;
        let (mut sort, mut picked) = (None, None);
        if let Some(i) = self.step(ui) {
            picked = Some(i);
            self.reveal = true;
        }
        egui::ScrollArea::horizontal().id_salt(("columns", self.at.table)).auto_shrink(false).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            let (head, _) = ui.allocate_exact_size(vec2(total, 30.0), Sense::hover());
            ui.painter().rect_filled(head, 0.0, theme::PANEL);
            let mut x = head.left() + 12.0;
            for (i, (c, w)) in t.columns.iter().zip(&widths).enumerate() {
                let r = Rect::from_min_size(pos2(x, head.top()), vec2(*w, head.height()));
                let resp = ui.interact(r, ui.scope_id().with(("column", i)), Sense::click());
                let on = self.sort.filter(|s| s.0 == i);
                let color = if on.is_some() || resp.hovered() { Color32::WHITE } else { theme::MUTED };
                let text = cell(ui, r, &c.title, theme::bold(12.0), color);
                if let Some((_, up)) = on {
                    let (c, h) = (pos2(text + 8.0, r.center().y), if up { 2.5 } else { -2.5 });
                    let arrow = vec![c + vec2(-4.0, h), c + vec2(0.0, -h), c + vec2(4.0, h)];
                    ui.painter().add(egui::Shape::convex_polygon(arrow, theme::ACCENT, egui::Stroke::NONE));
                }
                if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    // Up, down, and back to the order of the game
                    sort = Some(match on {
                        None => Some((i, true)),
                        Some((_, true)) => Some((i, false)),
                        Some(_) => None,
                    });
                }
                x += w;
            }
            let mut area = egui::ScrollArea::vertical().id_salt(("rows", self.at.table)).auto_shrink(false);
            if std::mem::take(&mut self.reveal) {
                let target = picked.map(|i| list[i].id.as_str()).or(self.at.selected.as_deref());
                if let Some(n) = self.shown.iter().position(|i| Some(list[*i].id.as_str()) == target) {
                    let view = ui.available_height();
                    let end = (self.shown.len() as f32 * ROW - view).max(0.0);
                    area = area.vertical_scroll_offset((n as f32 * ROW - view * 0.4).clamp(0.0, end));
                }
            }
            area.show_rows(ui, ROW, self.shown.len(), |ui, range| {
                for (n, &i) in range.clone().zip(&self.shown[range]) {
                    let (rect, resp) = ui.allocate_exact_size(vec2(total, ROW), Sense::click());
                    let on = self.at.selected.as_deref() == Some(&list[i].id);
                    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::ListBoxOption, true, on, &list[i].name));
                    let fill = match (on, resp.hovered()) {
                        (true, _) => theme::ACCENT_DIM,
                        (_, true) => theme::CARD,
                        _ if n % 2 == 1 => theme::PANEL.gamma_multiply(0.6),
                        _ => Color32::TRANSPARENT,
                    };
                    ui.painter().rect_filled(rect, 0.0, fill);
                    let mut x = rect.left() + 12.0;
                    for (k, (text, w)) in t.rows[i].iter().zip(&widths).enumerate() {
                        // The second column of the texts is the text itself.
                        let own = (translated && k == 1).then(|| text_in(&d, language, &list[i].id)).flatten().map(|t| t.replace('\n', " "));
                        cell(ui, Rect::from_min_size(pos2(x, rect.top()), vec2(*w, ROW)), own.as_deref().unwrap_or(text), FontId::proportional(13.0), theme::TEXT);
                        x += w;
                    }
                    if resp.clicked() {
                        picked = Some(i);
                    }
                    if resp.double_clicked() {
                        self.at.page = false;
                    }
                }
            });
        });
        if self.shown.is_empty() {
            ui.painter().text(ui.max_rect().center(), Align2::CENTER_CENTER, "Keine Treffer", FontId::proportional(14.0), theme::MUTED);
        }
        if let Some(s) = sort {
            (self.sort, self.dirty) = (s, true);
        }
        if let Some(i) = picked {
            let page = ["maps", "scripts"].contains(&self.at.table);
            if page {
                self.back.push(self.at.clone());
            }
            self.at.selected = Some(list[i].id.clone());
            self.at.page = page;
            let reveal = self.reveal;
            self.arrive();
            // The row was clicked, so it is in view.
            (self.reveal, self.dirty) = (reveal, false);
        }
    }

    /// The row the arrow keys lead to. Maps and scripts would replace the
    /// table at once.
    fn step(&self, ui: &Ui) -> Option<usize> {
        if ui.ctx().egui_wants_keyboard_input() || ["maps", "scripts"].contains(&self.at.table) {
            return None;
        }
        let delta = ui.input(|i| i.num_presses(egui::Key::ArrowDown) as i64 - i.num_presses(egui::Key::ArrowUp) as i64);
        let list = self.data.as_ref()?.table(self.at.table);
        let at = self.shown.iter().position(|i| Some(&list[*i].id) == self.at.selected.as_ref());
        let last = self.shown.len().checked_sub(1).filter(|_| delta != 0)?;
        self.shown.get(at.map_or(0, |p| p as i64 + delta).clamp(0, last as i64) as usize).copied()
    }

    /// The commands of a script with the texts they show
    fn script(&self, ui: &mut Ui, d: &Dataset, r: &Record, to: &mut Option<Go>) {
        let frame = egui::Frame::new().inner_margin(16);
        egui::ScrollArea::vertical().id_salt(("script", &r.id)).auto_shrink(false).show(ui, |ui| {
            frame.show(ui, |ui| {
                dense(ui);
                if r.value["language"] == "machine_code" {
                    ui.label(theme::muted("Dieses Skript ist Maschinencode und nicht übersetzt. Rechts steht, was sich darin sicher erkennen lässt."));
                    ui.add_space(8.0);
                    let texts = r.value["texts"].as_array().into_iter().flatten().filter_map(Value::as_str);
                    texts.for_each(|t| quote(ui, self.text(d, t)));
                    return;
                }
                for line in table::script(d, &r.value) {
                    if let Some(l) = &line.label {
                        ui.add_space(6.0);
                        ui.label(RichText::new(format!("{l}:")).monospace().color(theme::ACCENT));
                    }
                    ui.horizontal_wrapped(|ui| {
                        ui.add_space(20.0);
                        ui.spacing_mut().item_spacing.x = 6.0;
                        let color = if line.command == "unknown" || line.args.iter().any(|a| a.name == "unknown" && a.text != "class") { theme::ERROR } else { Color32::WHITE };
                        ui.label(RichText::new(&line.command).monospace().color(color));
                        for a in &line.args {
                            ui.label(theme::muted(&a.name));
                            self.linked(ui, d, &a.name, &a.text, a.id.as_deref(), to);
                        }
                    });
                    line.args.iter().filter_map(|a| a.id.as_deref()).filter(|i| i.starts_with("text/")).for_each(|t| quote(ui, self.text(d, t)));
                }
            });
        });
    }

    /// A value, as a link if it leads somewhere
    fn linked(&self, ui: &mut Ui, d: &Dataset, key: &str, text: &str, id: Option<&str>, to: &mut Option<Go>) {
        let Some(id) = id else {
            ui.label(text);
            return;
        };
        if ASSETS.contains(&key) {
            if let Some(name) = self.assets.get(id) {
                if ui.link(name).on_hover_text("Ansehen oder anhören").clicked() {
                    *to = Some(Go::Asset(id.to_owned()));
                }
                return;
            }
        } else if d.get(id).is_some() {
            if ui.link(text).on_hover_text(id).clicked() {
                *to = Some(Go::Record(id.to_owned()));
            }
            return;
        }
        ui.label(text);
    }

    /// Everything about the selected record, in the panel at the right
    pub fn show_side(&mut self, ui: &mut Ui, source: &Arc<dyn Source>) -> Option<Action> {
        let d = self.data.clone()?;
        let Some(r) = self.at.selected.as_ref().and_then(|id| d.get(id)) else {
            ui.label(theme::muted("Wähle eine Zeile aus, um alles dazu zu sehen. Ein Klick auf eine Spalte sortiert die Tabelle."));
            return None;
        };
        let mut to = None;
        ui.label(theme::title(d.label(&r.id)));
        ui.horizontal(|ui| {
            ui.label(theme::muted(&r.id));
            if ui.small_button("ID kopieren").clicked() {
                ui.ctx().copy_text(r.id.clone());
            }
        });
        let focus = if self.at.page && self.at.table == "maps" { self.map.focus(r) } else { None };
        egui::ScrollArea::vertical().id_salt(("record", &r.id)).auto_shrink(false).show(ui, |ui| {
            dense(ui);
            if let Some((title, v)) = focus {
                theme::card().show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(RichText::new(title).font(theme::bold(14.0)).color(Color32::WHITE));
                    spoken(&d, v).iter().for_each(|t| quote(ui, self.text(&d, t)));
                    self.fields(ui, &d, v, &mut to);
                });
                ui.add_space(6.0);
            }
            if !self.at.page {
                self.thumbs(ui, source, &r.value, &mut to);
            }
            self.fields(ui, &d, &r.value, &mut to);
            if !self.users.is_empty() {
                egui::CollapsingHeader::new(format!("Kommt vor in ({})", self.users.len())).id_salt("users").show(ui, |ui| {
                    for id in self.users.iter().take(300) {
                        let table = d.tables().find(|t| t.2.first().is_some_and(|f| same_kind(&f.id, id))).map_or("", |t| t.1);
                        ui.horizontal_wrapped(|ui| {
                            ui.label(theme::muted(table));
                            if ui.link(d.label(id)).on_hover_text(id).clicked() {
                                to = Some(Go::Record(id.clone()));
                            }
                        });
                    }
                });
            }
        });
        self.go(to?)
    }

    fn thumbs(&mut self, ui: &mut Ui, source: &Arc<dyn Source>, v: &Value, to: &mut Option<Go>) {
        let list = v["pictures"].as_array().into_iter().flatten().chain([&v["picture"]]);
        let list: Vec<&str> = list.filter_map(Value::as_str).take(6).collect();
        if list.is_empty() {
            return;
        }
        ui.horizontal_wrapped(|ui| {
            for path in list {
                let (rect, resp) = ui.allocate_exact_size(vec2(96.0, 96.0), Sense::click());
                ui.painter().rect_filled(rect, theme::RADIUS, theme::CARD);
                if let Some(p) = self.pictures.get(ui.ctx(), source, path) {
                    super::texture_view::paint(ui, &p.handle, p.width, p.height, rect.shrink(4.0));
                }
                theme::outline(ui.painter(), rect, resp.hovered());
                if resp.on_hover_text(self.assets.get(path).map_or(path, String::as_str)).clicked() {
                    *to = Some(Go::Asset(path.to_owned()));
                }
            }
        });
        ui.add_space(4.0);
    }

    /// All fields of an object: single values first, then lists to unfold
    fn fields(&self, ui: &mut Ui, d: &Dataset, v: &Value, to: &mut Option<Go>) {
        let Some(map) = v.as_object() else { return };
        // Shown in another place: heading, pictures, grid of the map, commands
        let hidden = ["id", "name", "picture", "pictures", "fields", "commands"];
        let shown = || map.iter().filter(|(k, v)| !hidden.contains(&k.as_str()) && !v.is_null() && v.as_array().is_none_or(|l| !l.is_empty()));
        let simple = |v: &Value| match v {
            Value::Object(_) => false,
            Value::Array(l) => l.len() <= 6 && !l.iter().any(Value::is_object),
            _ => true,
        };
        for (k, v) in shown().filter(|(_, v)| simple(v)) {
            if ["text", "description"].contains(&k.as_str()) && !v.as_str().is_some_and(|s| s.starts_with("text/")) {
                ui.label(theme::muted(words::field(k)));
                // The record of a text shows it in the chosen language.
                let own = (k == "text" && self.at.table == "texts").then(|| self.text(d, map.get("id")?.as_str()?)).flatten();
                block(ui, own.unwrap_or(v.as_str().unwrap_or_default()));
                continue;
            }
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                ui.label(theme::muted(words::field(k)));
                self.values(ui, d, k, v, to);
            });
        }
        for (k, v) in shown().filter(|(_, v)| !simple(v)) {
            let title = match v {
                Value::Array(l) => format!("{} ({})", words::field(k), l.len()),
                _ => words::field(k),
            };
            let open = ["stats", "dex", "party", "evolutions", "areas"].contains(&k.as_str());
            egui::CollapsingHeader::new(title).id_salt(k).default_open(open).show(ui, |ui| match v {
                Value::Array(l) if l.iter().any(Value::is_object) => {
                    for (n, e) in l.iter().enumerate().take(500) {
                        ui.push_id(n, |ui| self.entry(ui, d, k, e, to));
                    }
                }
                Value::Array(_) => _ = ui.horizontal_wrapped(|ui| self.values(ui, d, k, v, to)),
                _ => self.fields(ui, d, v, to),
            });
        }
    }

    /// One element of a list in as few lines as possible
    fn entry(&self, ui: &mut Ui, d: &Dataset, key: &str, e: &Value, to: &mut Option<Go>) {
        let Some(map) = e.as_object() else { return };
        // Lists in lists, such as the Pokémon of a time of day
        let nested: Vec<_> = map.iter().filter(|(_, v)| v.as_array().is_some_and(|l| l.iter().any(Value::is_object))).collect();
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 5.0;
            if key == "slots" {
                self.values(ui, d, "pokemon", &e["pokemon"], to);
                let (a, b) = (d.plain(&e["min_level"]), d.plain(&e["max_level"]));
                // Some lists only say which Pokémon there are.
                if a.is_empty() && e["chance"].is_null() && e["weight"].is_null() {
                    return;
                }
                ui.label(if a == b { format!("Lv. {a}") } else { format!("Lv. {a}–{b}") });
                // Where the game chooses among those that fit, there is no fixed chance.
                let share = if e["weight"].is_null() { format!("{} %", d.plain(&e["chance"])) } else { format!("Gewichtung {}", d.plain(&e["weight"])) };
                ui.label(theme::muted(share));
                for k in ["edition", "times", "tera_type", "needs_flag"].iter().filter(|k| !e[**k].is_null()) {
                    self.values(ui, d, k, &e[*k], to);
                }
                return;
            }
            let mut own: Vec<_> = map.iter().filter(|(k, v)| !v.is_null() && !nested.iter().any(|n| n.0 == *k)).collect();
            // What it is about comes before the details.
            let first = ["number", "pokemon", "move", "to", "trainer", "map", "to_map", "item", "direction", "level"];
            own.sort_by_key(|(k, _)| first.iter().position(|f| f == k).unwrap_or(first.len()));
            for (k, v) in own {
                if v.as_array().is_some_and(Vec::is_empty) || *v == Value::Bool(false) {
                    continue;
                }
                // "TACKLE" needs no "Attacke" in front of it.
                if !v.as_str().is_some_and(|s| d.get(s).is_some()) || ["to_map", "map"].contains(&k.as_str()) {
                    ui.label(theme::muted(words::field(k)));
                }
                if v.is_object() { _ = ui.label(d.plain(v)) } else { self.values(ui, d, k, v, to) }
            }
        });
        for (k, v) in nested {
            ui.indent(k, |ui| v.as_array().into_iter().flatten().for_each(|e| self.entry(ui, d, k, e, to)));
        }
        ui.add_space(3.0);
    }

    fn values(&self, ui: &mut Ui, d: &Dataset, key: &str, v: &Value, to: &mut Option<Go>) {
        match v {
            Value::Array(l) => l.iter().for_each(|v| self.values(ui, d, key, v, to)),
            Value::String(s) if self.assets.contains_key(s) || d.get(s).is_some() => self.linked(ui, d, key, &d.label(s), Some(s), to),
            Value::String(s) if !TEXTS.contains(&key) => _ = ui.label(words::value(s)),
            Value::String(s) => _ = ui.label(s),
            v => _ = ui.label(d.plain(v)),
        }
    }
}

/// A text in a language, or in the one of the records until that is read
fn text_in<'a>(d: &'a Dataset, language: Option<usize>, id: &str) -> Option<&'a str> {
    d.text(id, language.filter(|l| d.languages.get(*l).is_some_and(|l| l.ready().is_some())))
}

/// Lines of text, not rows of buttons
fn dense(ui: &mut Ui) {
    ui.spacing_mut().item_spacing.y = 4.0;
    ui.spacing_mut().interact_size.y = 18.0;
}

/// "map/1" and "map/2"
fn same_kind(a: &str, b: &str) -> bool {
    a.split('/').next() == b.split('/').next()
}

/// The ids of the texts somebody says, from the own fields or the script
pub fn spoken(d: &Dataset, v: &Value) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut add = |v: &Value| {
        if let Some(s) = v.as_str().filter(|s| s.starts_with("text/") && !out.iter().any(|o| o == s)) {
            out.push(s.to_owned());
        }
    };
    ["text", "text_before", "text_beaten", "text_after", "description_text", "goal_text"].iter().for_each(|k| add(&v[*k]));
    v["steps"].as_array().into_iter().flatten().for_each(|s| ["description_text", "goal_text"].iter().for_each(|k| add(&s[*k])));
    v["talks"].as_array().into_iter().flatten().for_each(|t| add(&t["text"]));
    if let Some(r) = v["script"].as_str().and_then(|s| d.get(s)) {
        r.value["commands"].as_array().into_iter().flatten().filter_map(Value::as_object).flat_map(|c| c.values()).for_each(&mut add);
        r.value["texts"].as_array().into_iter().flatten().for_each(&mut add);
    }
    out.truncate(12);
    out
}

/// A text of the game with its line breaks
fn block(ui: &mut Ui, text: &str) {
    egui::Frame::new().fill(theme::BG).corner_radius(theme::RADIUS).inner_margin(8).show(ui, |ui| {
        ui.add(egui::Label::new(text).selectable(true).wrap());
    });
}

fn quote(ui: &mut Ui, text: Option<&str>) {
    if let Some(t) = text {
        ui.horizontal(|ui| {
            ui.add_space(20.0);
            block(ui, t);
        });
    }
}

/// Paints text cut off at the end of its cell and returns where it ends.
fn cell(ui: &Ui, r: Rect, text: &str, font: FontId, color: Color32) -> f32 {
    if text.is_empty() || !ui.is_rect_visible(r) {
        return r.left();
    }
    let mut job = egui::text::LayoutJob::simple_singleline(text.to_owned(), font, color);
    job.wrap = egui::text::TextWrapping::truncate_at_width((r.width() - 10.0).max(10.0));
    let galley = ui.painter().layout_job(job);
    let size = galley.size();
    ui.painter().galley(pos2(r.left(), r.center().y - size.y / 2.0), galley, color);
    r.left() + size.x
}

/// Numbers by value, everything else as text, empty cells last
fn compare(a: &str, b: &str) -> Ordering {
    match (a.parse::<f64>(), b.parse::<f64>()) {
        (Ok(a), Ok(b)) => a.total_cmp(&b),
        _ => a.is_empty().cmp(&b.is_empty()).then_with(|| a.to_lowercase().cmp(&b.to_lowercase())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn view() -> DataView {
        let mut d = Dataset::default();
        d.add("pokemon", "pokemon/1", "A", json!({"number": 1, "stats": {"hp": 9}}));
        d.add("pokemon", "pokemon/2", "B", json!({"number": 2, "stats": {"hp": 10}, "evolutions": [{"to": "pokemon/1"}]}));
        d.add("maps", "map/1", "Route", json!({"width": 2, "height": 2, "people": [{"x": 0, "y": 0, "script": "script/1"}]}));
        d.add("scripts", "script/1", "Route", json!({"commands": [{"command": "say", "text": "text/1"}]}));
        d.add("texts", "text/1", "Hi", json!({"text": "Hi"}));
        DataView { data: Some(Arc::new(d)), at: Place { table: "pokemon", ..Default::default() }, dirty: true, ..Default::default() }
    }

    #[test]
    fn numbers_are_sorted_by_value() {
        let mut v = view();
        v.sort = Some((2, false));
        v.refresh();
        assert_eq!(v.shown, [1, 0]);
        assert_eq!((compare("9", "10"), compare("", "a"), compare("b", "A")), (Ordering::Less, Ordering::Greater, Ordering::Greater));
    }

    #[test]
    fn links_can_be_followed_and_taken_back() {
        let mut v = view();
        v.open("pokemon/2");
        v.open("pokemon/1");
        assert_eq!(v.users, ["pokemon/2"]);
        v.open("map/1");
        assert!(v.at.page && v.back.len() == 2);
        v.at = v.back.pop().unwrap();
        assert_eq!(v.at.selected.as_deref(), Some("pokemon/1"));
    }

    #[test]
    fn the_search_counts_all_tables() {
        let mut v = view();
        v.search = "hi".into();
        v.refresh();
        assert_eq!((v.hits["texts"], v.hits["scripts"], v.hits["pokemon"], v.shown.len()), (1, 1, 0, 0));
        let d = v.data.clone().unwrap();
        assert_eq!(spoken(&d, &d.get("map/1").unwrap().value["people"][0]), ["text/1"]);
    }

    #[test]
    fn texts_can_be_shown_and_found_in_another_language() {
        let mut v = view();
        let language = pkm_rom_viewer::gamedata::languages::Language::new(("fr", "Französisch"), || [("text/1".to_owned(), "Salut".to_owned())].into());
        Arc::get_mut(v.data.as_mut().unwrap()).unwrap().languages.push(language);
        let d = v.data.clone().unwrap();
        (v.language, v.search, v.at.table) = (Some(0), "salut".into(), "texts");
        v.refresh();
        // Not read yet
        assert_eq!((v.shown.len(), v.text(&d, "text/1")), (0, Some("Hi")));
        d.languages[0].texts();
        v.refresh();
        assert_eq!((v.shown.as_slice(), v.hits["texts"], v.text(&d, "text/1")), (&[0][..], 1, Some("Salut")));
    }
}
