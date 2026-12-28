//! Left panel: asset type, search and grouped list.

use super::theme::{self, Mark};
use eframe::egui::{self, Ui};
use pkm_rom_viewer::library::{Asset, Kind};
use std::collections::{BTreeSet, HashSet};

const KINDS: [Kind; 4] = [Kind::Model, Kind::Texture, Kind::Sound, Kind::World];

enum Row {
    Group { name: String, items: Vec<usize>, open: bool },
    Asset(usize),
}

/// Height of a row
const ROW: f32 = 26.0;

/// Scroll position that shows a row a bit above the middle. Past the end of the
/// list, egui would draw one frame of empty space before it jumps back.
fn offset_to(row: usize, rows: usize, view: f32) -> f32 {
    let end = (rows as f32 * ROW - view).max(0.0);
    (row as f32 * ROW - view * 0.4).clamp(0.0, end)
}

pub struct Browser {
    pub kind: Kind,
    /// The game has data as well, and they are shown in place of the assets.
    pub has_data: bool,
    pub data: bool,
    pub search: String,
    pub selected: Option<usize>,
    open: HashSet<(Kind, String)>,
    counts: [usize; 4],
    rows: Vec<Row>,
    dirty: bool,
    reveal: bool,
    /// What is ticked for export, of all kinds
    pub marked: BTreeSet<usize>,
    /// Where a range of ticks starts
    anchor: Option<usize>,
    /// Set in the frame in which the user asks to export these
    pub export: Option<Vec<usize>>,
}

impl Browser {
    pub fn new(assets: &[Asset]) -> Self {
        let counts = KINDS.map(|k| assets.iter().filter(|a| a.kind == k).count());
        Self {
            kind: KINDS.into_iter().zip(counts).find(|k| k.1 > 0).map_or(Kind::Model, |k| k.0), has_data: false, data: false, search: String::new(), selected: None, open: HashSet::new(), counts,
            rows: Vec::new(), dirty: true, reveal: false,
            marked: BTreeSet::new(), anchor: None, export: None,
        }
    }

    /// Selects an asset and scrolls it into view.
    pub fn select(&mut self, assets: &[Asset], i: usize) {
        self.data = false;
        self.kind = assets[i].kind;
        self.open.insert((self.kind, assets[i].group.clone()));
        self.selected = Some(i);
        self.dirty = true;
        self.reveal = true;
    }

    /// Switches to the models, textures, sounds or maps.
    pub fn show_kind(&mut self, kind: Kind) {
        self.data = false;
        self.kind = kind;
        self.dirty = true;
    }

    fn rebuild(&mut self, assets: &[Asset]) {
        let needles: Vec<String> = self.search.to_lowercase().split_whitespace().map(str::to_owned).collect();
        let mut groups: Vec<(String, Vec<usize>)> = Vec::new();
        for (i, a) in assets.iter().enumerate().filter(|(_, a)| a.kind == self.kind) {
            if !needles.is_empty() {
                let hay = format!("{} {} {}", a.name, a.path, a.group).to_lowercase();
                if !needles.iter().all(|n| hay.contains(n)) {
                    continue;
                }
            }
            match groups.iter_mut().find(|g| g.0 == a.group) {
                Some(g) => g.1.push(i),
                None => groups.push((a.group.clone(), vec![i])),
            }
        }
        // What could not be assigned comes last.
        let rest = |n: &str| n.starts_with("Weitere ") || n.ends_with("· Weitere") || n == "Testmodelle";
        groups.sort_by_key(|(n, _)| (rest(n), !n.starts_with("Pokémon") && n != "Overworld", n.to_lowercase()));
        self.rows.clear();
        for (name, items) in groups {
            let open = !needles.is_empty() || self.open.contains(&(self.kind, name.clone()));
            let list = if open { items.clone() } else { Vec::new() };
            self.rows.push(Row::Group { name, items, open });
            self.rows.extend(list.into_iter().map(Row::Asset));
        }
        self.dirty = false;
    }

    /// Returns the asset the user picked in this frame.
    pub fn show(&mut self, ui: &mut Ui, assets: &[Asset]) -> Option<usize> {
        let names = ["Modelle", "Texturen", "Sounds", "Welt"];
        let present: Vec<_> = KINDS.into_iter().zip(names).zip(self.counts).filter(|(_, n)| *n > 0).collect();
        // There is only room for numbers next to a few names.
        let short = present.len() + usize::from(self.has_data) > 3;
        let label = |name: &str, n: usize| if short { name.to_owned() } else { format!("{name} {n}") };
        let mut labels: Vec<_> = present.into_iter().map(|((k, name), n)| (Some(k), label(name, n))).collect();
        if self.has_data {
            labels.push((None, "Daten".into()));
        }
        let mut tab = (!self.data).then_some(self.kind);
        if theme::segmented(ui, &mut tab, &labels) {
            self.data = tab.is_none();
            self.kind = tab.unwrap_or(self.kind);
            self.dirty = true;
        }
        if self.data {
            return None;
        }
        ui.add_space(2.0);
        let edit = egui::TextEdit::singleline(&mut self.search)
            .hint_text("Suchen …")
            .desired_width(f32::INFINITY)
            .margin(egui::Margin::symmetric(10, 7));
        self.dirty |= ui.add(edit).changed();
        ui.add_space(2.0);
        if self.dirty {
            self.rebuild(assets);
        }
        let step = self.keyboard(ui);

        self.export_bar(ui, assets);

        let mut picked = step;
        if self.rows.is_empty() {
            ui.add_space(20.0);
            ui.vertical_centered(|ui| ui.label(theme::muted("Keine Treffer")));
            return picked;
        }
        let mut area = egui::ScrollArea::vertical().id_salt(("assets", self.kind)).auto_shrink(false);
        if std::mem::take(&mut self.reveal) || step.is_some() {
            let target = picked.or(self.selected);
            if let Some(r) = self.rows.iter().position(|r| matches!(r, Row::Asset(i) if Some(*i) == target)) {
                area = area.vertical_scroll_offset(offset_to(r, self.rows.len(), ui.available_height()));
            }
        }
        ui.spacing_mut().item_spacing.y = 0.0;
        let mut toggled = None;
        let mut ticked = None;
        // Room for the checkbox in front of the names
        let (indent, mark_x) = (36.0, 31.0);
        area.show_rows(ui, ROW, self.rows.len(), |ui, range| {
            for row in &self.rows[range] {
                match row {
                    Row::Group { name, items, open } => {
                        let r = theme::group_row(ui, *open, name, items.len(), indent);
                        let mark = self.mark(items);
                        let hint = format!("Für den Export auswählen: {}", super::amount(self.kind, items.len()));
                        if theme::row_mark(ui, &r, mark_x, mark, name).on_hover_text(hint).clicked() {
                            ticked = Some((items.clone(), mark != Mark::All));
                        }
                        if r.clicked() {
                            toggled = Some(name.clone());
                        }
                    }
                    Row::Asset(i) => {
                        let r = theme::row(ui, self.selected == Some(*i), &assets[*i].name, "", indent);
                        let mark = self.mark(&[*i]);
                        let hint = "Für den Export auswählen, mit Umschalt bis hierher";
                        if theme::row_mark(ui, &r, mark_x, mark, &assets[*i].name).on_hover_text(hint).clicked() {
                            let range = ui.input(|i| i.modifiers.shift);
                            ticked = Some((self.range(*i, range), range || mark == Mark::None));
                            self.anchor = Some(*i);
                        }
                        if r.on_hover_text(&assets[*i].path).clicked() {
                            picked = Some(*i);
                        }
                    }
                }
            }
        });
        if let Some((items, on)) = ticked {
            if on {
                self.marked.extend(items);
            } else {
                items.iter().for_each(|i| _ = self.marked.remove(i));
            }
            ui.ctx().request_repaint();
        }
        if let Some(g) = toggled {
            let key = (self.kind, g);
            if !self.open.remove(&key) {
                self.open.insert(key);
            }
            self.dirty = true;
            ui.ctx().request_repaint();
        }
        if picked.is_some() {
            self.selected = picked;
        }
        picked
    }

    fn mark(&self, items: &[usize]) -> Mark {
        match items.iter().filter(|i| self.marked.contains(i)).count() {
            0 => Mark::None,
            n if n == items.len() => Mark::All,
            _ => Mark::Some,
        }
    }

    /// The model alone, or all listed ones since the last tick.
    fn range(&self, i: usize, extend: bool) -> Vec<usize> {
        let at = |i: usize| self.rows.iter().position(|r| matches!(r, Row::Asset(a) if *a == i));
        let (Some(a), Some(b)) = (self.anchor.filter(|_| extend).and_then(at), at(i)) else { return vec![i] };
        let rows = &self.rows[a.min(b)..=a.max(b)];
        rows.iter().filter_map(|r| if let Row::Asset(i) = r { Some(*i) } else { None }).collect()
    }

    /// Below the list, as long as something of this kind is ticked.
    fn export_bar(&mut self, ui: &mut Ui, assets: &[Asset]) {
        let kind = self.kind;
        let list: Vec<usize> = self.marked.iter().copied().filter(|&i| assets[i].kind == kind).collect();
        if list.is_empty() {
            return;
        }
        let frame = egui::Frame::new().inner_margin(egui::Margin { top: 10, ..Default::default() });
        egui::Panel::bottom("export").show_separator_line(false).frame(frame).show(ui, |ui| {
            ui.horizontal(|ui| {
                let hint = match kind {
                    Kind::Texture => "Schreibt jede Textur als PNG-Datei in den Export-Ordner und ersetzt gleichnamige",
                    Kind::Sound => "Schreibt jeden Sound als WAV-Datei in den Export-Ordner und ersetzt gleichnamige",
                    Kind::World => "Schreibt jede Karte mit allen Modellen als GLB-Datei in den Export-Ordner, offene Welten in Kacheln, und ersetzt gleichnamige",
                    _ => "Schreibt jedes Modell als GLB-Datei in den Export-Ordner und ersetzt gleichnamige",
                };
                let text = format!("{} exportieren", super::amount(kind, list.len()));
                let size = egui::vec2(ui.available_width() - 90.0, 30.0);
                if ui.add(theme::primary(text).min_size(size)).on_hover_text(hint).clicked() {
                    self.export = Some(list);
                }
                let size = egui::vec2(ui.available_width(), 30.0);
                if ui.add(egui::Button::new("Aufheben").min_size(size)).on_hover_text("Auswahl aufheben").clicked() {
                    self.marked.retain(|&i| assets[i].kind != kind);
                }
            });
        });
    }

    /// Up/down moves through the visible assets and stops at both ends.
    fn keyboard(&self, ui: &Ui) -> Option<usize> {
        if ui.ctx().egui_wants_keyboard_input() {
            return None;
        }
        let delta = ui.input(|i| {
            i.num_presses(egui::Key::ArrowDown) as i64 - i.num_presses(egui::Key::ArrowUp) as i64
        });
        if delta == 0 {
            return None;
        }
        let items: Vec<usize> =
            self.rows.iter().filter_map(|r| if let Row::Asset(i) = r { Some(*i) } else { None }).collect();
        let at = items.iter().position(|i| Some(*i) == self.selected).map_or(0, |p| p as i64 + delta);
        let last = items.len().checked_sub(1)?;
        items.get(at.clamp(0, last as i64) as usize).copied().filter(|i| Some(*i) != self.selected)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::testing::Driver;
    use eframe::egui::{Key, pos2};

    fn assets() -> Vec<Asset> {
        let asset = |kind, group: &str, name: &str| Asset {
            kind, group: group.into(), name: name.into(), path: format!("path/{name}"),
        };
        vec![
            asset(Kind::Model, "Karten", "map"),
            asset(Kind::Model, "Pokémon", "eins"),
            asset(Kind::Model, "Pokémon", "zwei"),
            asset(Kind::Sound, "Musik", "lied"),
        ]
    }

    /// With the group of the Pokémon and the music unfolded
    fn unfolded(assets: &[Asset]) -> Browser {
        let mut b = Browser::new(assets);
        b.open.extend([(Kind::Model, "Pokémon".into()), (Kind::Sound, "Musik".into()), (Kind::World, "Overworld".into())]);
        b
    }

    #[test]
    fn everything_is_folded_at_first() {
        let assets = assets();
        let mut b = Browser::new(&assets);
        Driver::new().frame(vec![], &mut |ui| {
            b.show(ui, &assets);
        });
        assert_eq!(names(&b, &assets), ["Pokémon", "Karten"]);
    }

    fn names(b: &Browser, assets: &[Asset]) -> Vec<String> {
        b.rows
            .iter()
            .map(|r| match r {
                Row::Group { name, .. } => name.clone(),
                Row::Asset(i) => assets[*i].name.clone(),
            })
            .collect()
    }

    #[test]
    fn click_keys_and_groups() {
        let assets = assets();
        let mut b = unfolded(&assets);
        let mut d = Driver::new();
        let mut picked = Vec::new();
        macro_rules! ui {
            () => {
                &mut |ui: &mut Ui| {
                    picked.extend(b.show(ui, &assets));
                }
            };
        }
        d.frame(vec![], ui!());
        d.frame(vec![], ui!());
        assert_eq!(names(&b, &assets), ["Pokémon", "eins", "zwei", "Karten"]);

        // Segmented control, search field and gaps end at about 90 points.
        let row = |i: usize| pos2(100.0, 95.0 + 26.0 * i as f32);
        d.click(row(1), ui!());
        assert_eq!(picked, [1]);
        d.key(Key::ArrowDown, ui!());
        assert_eq!(picked, [1, 2]);
        d.click(row(0), ui!());
        assert_eq!(names(&b, &assets), ["Pokémon", "Karten"]);
    }

    #[test]
    fn arrow_keys_stop_at_the_ends() {
        let assets = assets();
        let mut b = unfolded(&assets);
        let mut d = Driver::new();
        let mut key = |b: &mut Browser, k| {
            let mut picked = None;
            d.key(k, &mut |ui: &mut Ui| picked = picked.or(b.show(ui, &assets)));
            picked
        };
        b.select(&assets, 2);
        // Nothing is loaded again when the list does not go on.
        assert_eq!(key(&mut b, Key::ArrowDown), None);
        assert_eq!(key(&mut b, Key::ArrowUp), Some(1));
        assert_eq!(key(&mut b, Key::ArrowUp), None);
        // All groups folded
        b.open.clear();
        b.dirty = true;
        assert_eq!(key(&mut b, Key::ArrowDown), None);
        assert_eq!(key(&mut b, Key::ArrowDown), None);
    }

    #[test]
    fn the_list_never_scrolls_past_its_end() {
        assert_eq!(offset_to(0, 100, 520.0), 0.0);
        assert_eq!(offset_to(50, 100, 520.0), 50.0 * ROW - 208.0);
        assert_eq!(offset_to(99, 100, 520.0), 100.0 * ROW - 520.0);
        // Everything fits
        assert_eq!(offset_to(9, 10, 520.0), 0.0);
    }

    #[test]
    fn ticking_models_and_groups() {
        let assets = assets();
        let mut b = unfolded(&assets);
        let mut d = Driver::new();
        let mut picked = Vec::new();
        macro_rules! click {
            ($row:expr) => {
                d.click(pos2(31.0, 95.0 + 26.0 * $row as f32), &mut |ui: &mut Ui| picked.extend(b.show(ui, &assets)));
            };
        }
        click!(1);
        assert_eq!((b.mark(&[1]), b.mark(&[1, 2])), (Mark::All, Mark::Some));
        // A partly ticked group becomes a full one, then an empty one.
        click!(0);
        assert_eq!(b.marked, BTreeSet::from([1, 2]));
        click!(0);
        assert!(b.marked.is_empty());
        // Folded groups can be ticked as well, and ticking opens nothing.
        click!(3);
        assert_eq!(b.marked, BTreeSet::from([0]));
        assert!(picked.is_empty());
        assert_eq!(names(&b, &assets), ["Pokémon", "eins", "zwei", "Karten"]);
        // The export button sits at the bottom of the panel.
        d.click(pos2(100.0, 580.0), &mut |ui: &mut Ui| picked.extend(b.show(ui, &assets)));
        assert_eq!(b.export, Some(vec![0]));
    }

    #[test]
    fn models_and_textures_are_exported_apart() {
        let mut assets = assets();
        assets.push(Asset { kind: Kind::Texture, group: "Items".into(), name: "Ball".into(), path: "t".into() });
        let mut b = unfolded(&assets);
        b.marked.insert(0);
        b.kind = Kind::Texture;
        let mut d = Driver::new();
        let mut ui = |ui: &mut Ui| _ = b.show(ui, &assets);
        // The box of the category, then the button below the list
        d.click(pos2(31.0, 95.0), &mut ui);
        d.click(pos2(100.0, 580.0), &mut ui);
        assert_eq!(b.export, Some(vec![4]));
        // Clearing the textures leaves the models ticked.
        d.click(pos2(370.0, 580.0), &mut |ui: &mut Ui| _ = b.show(ui, &assets));
        assert_eq!(b.marked, BTreeSet::from([0]));
    }

    #[test]
    fn maps_can_be_ticked_and_exported() {
        let mut assets = assets();
        assets.push(Asset { kind: Kind::World, group: "Overworld".into(), name: "Karte".into(), path: "w".into() });
        let mut b = unfolded(&assets);
        b.kind = Kind::World;
        let mut d = Driver::new();
        let mut ui = |ui: &mut Ui| _ = b.show(ui, &assets);
        d.click(pos2(31.0, 95.0 + 26.0), &mut ui);
        d.click(pos2(100.0, 580.0), &mut ui);
        assert_eq!(b.export, Some(vec![4]));
    }

    #[test]
    fn ranges_follow_the_list() {
        let assets = assets();
        let mut b = unfolded(&assets);
        b.open.insert((Kind::Model, "Karten".into()));
        b.rebuild(&assets);
        b.anchor = Some(2);
        assert_eq!(b.range(0, true), [2, 0]);
        assert_eq!(b.range(0, false), [0]);
    }

    #[test]
    fn search_unfolds_matches() {
        let assets = assets();
        let mut b = unfolded(&assets);
        b.search = "MAP".into();
        Driver::new().frame(vec![], &mut |ui| {
            b.show(ui, &assets);
        });
        assert_eq!(names(&b, &assets), ["Karten", "map"]);
    }

    #[test]
    fn switching_the_kind_changes_the_list() {
        let assets = assets();
        let mut b = unfolded(&assets);
        let mut d = Driver::new();
        d.click(pos2(340.0, 20.0), &mut |ui| {
            b.show(ui, &assets);
        });
        assert!(b.kind == Kind::Sound);
        assert_eq!(names(&b, &assets), ["Musik", "lied"]);
    }
}
