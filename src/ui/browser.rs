//! Left panel: asset type, search and grouped list.

use super::theme;
use eframe::egui::{self, Ui};
use pkm_rom_viewer::library::{Asset, Kind};
use std::collections::HashSet;

const KINDS: [Kind; 4] = [Kind::Model, Kind::Texture, Kind::Sound, Kind::World];

enum Row {
    Group { name: String, count: usize, open: bool },
    Asset(usize),
}

pub struct Browser {
    pub kind: Kind,
    pub search: String,
    pub selected: Option<usize>,
    open: HashSet<(Kind, String)>,
    counts: [usize; 4],
    rows: Vec<Row>,
    dirty: bool,
    reveal: bool,
}

impl Browser {
    pub fn new(assets: &[Asset]) -> Self {
        let counts = KINDS.map(|k| assets.iter().filter(|a| a.kind == k).count());
        let mut open = HashSet::new();
        for k in KINDS {
            // Start with the most interesting group unfolded.
            let mut groups = assets.iter().filter(|a| a.kind == k).map(|a| &a.group);
            let first = groups.clone().find(|g| g.starts_with("Pokémon") || matches!(g.as_str(), "Musik" | "Overworld")).or(groups.next());
            open.extend(first.map(|g| (k, g.clone())));
        }
        Self {
            kind: Kind::Model, search: String::new(), selected: None, open, counts,
            rows: Vec::new(), dirty: true, reveal: false,
        }
    }

    /// Selects an asset and scrolls it into view.
    pub fn select(&mut self, assets: &[Asset], i: usize) {
        self.kind = assets[i].kind;
        self.open.insert((self.kind, assets[i].group.clone()));
        self.selected = Some(i);
        self.dirty = true;
        self.reveal = true;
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
        // Named categories first, generic archives last.
        groups.sort_by_key(|(n, _)| (n.starts_with("Archiv ") || n == "Weitere Modelle", !n.starts_with("Pokémon") && n != "Overworld", n.to_lowercase()));
        self.rows.clear();
        for (name, items) in groups {
            let open = !needles.is_empty() || self.open.contains(&(self.kind, name.clone()));
            self.rows.push(Row::Group { name, count: items.len(), open });
            if open {
                self.rows.extend(items.into_iter().map(Row::Asset));
            }
        }
        self.dirty = false;
    }

    /// Returns the asset the user picked in this frame.
    pub fn show(&mut self, ui: &mut Ui, assets: &[Asset]) -> Option<usize> {
        let mut labels = vec![
            (Kind::Model, format!("Modelle {}", self.counts[0])),
            (Kind::Texture, format!("Texturen {}", self.counts[1])),
            (Kind::Sound, format!("Sounds {}", self.counts[2])),
        ];
        if self.counts[3] > 0 {
            labels.iter_mut().for_each(|l| l.1.truncate(l.1.find(' ').unwrap_or(0)));
            labels.push((Kind::World, "Welt".into()));
        }
        self.dirty |= theme::segmented(ui, &mut self.kind, &labels);
        ui.add_space(2.0);
        let edit = egui::TextEdit::singleline(&mut self.search)
            .hint_text("Suchen …")
            .desired_width(f32::INFINITY)
            .margin(egui::Margin::symmetric(10, 7));
        self.dirty |= ui.add(edit).changed();
        ui.add_space(2.0);
        let step = self.keyboard(ui);
        if self.dirty {
            self.rebuild(assets);
        }

        let mut picked = step;
        if self.rows.is_empty() {
            ui.add_space(20.0);
            ui.vertical_centered(|ui| ui.label(theme::muted("Keine Treffer")));
            return picked;
        }
        let height = 26.0;
        let mut area = egui::ScrollArea::vertical().id_salt(("assets", self.kind)).auto_shrink(false);
        if std::mem::take(&mut self.reveal) || step.is_some() {
            let target = picked.or(self.selected);
            if let Some(r) = self.rows.iter().position(|r| matches!(r, Row::Asset(i) if Some(*i) == target)) {
                let view = ui.available_height();
                area = area.vertical_scroll_offset((r as f32 * height - view * 0.4).max(0.0));
            }
        }
        ui.spacing_mut().item_spacing.y = 0.0;
        let mut toggled = None;
        area.show_rows(ui, height, self.rows.len(), |ui, range| {
            for row in &self.rows[range] {
                match row {
                    Row::Group { name, count, open } => {
                        if theme::group_row(ui, *open, name, *count).clicked() {
                            toggled = Some(name.clone());
                        }
                    }
                    Row::Asset(i) => {
                        let r = theme::row(ui, self.selected == Some(*i), &assets[*i].name, "", 24.0);
                        if r.on_hover_text(&assets[*i].path).clicked() {
                            picked = Some(*i);
                        }
                    }
                }
            }
        });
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

    /// Up/down moves through the visible assets.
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
        items.get(at.clamp(0, items.len() as i64 - 1) as usize).copied()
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
        let mut b = Browser::new(&assets);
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
    fn search_unfolds_matches() {
        let assets = assets();
        let mut b = Browser::new(&assets);
        b.search = "MAP".into();
        Driver::new().frame(vec![], &mut |ui| {
            b.show(ui, &assets);
        });
        assert_eq!(names(&b, &assets), ["Karten", "map"]);
    }

    #[test]
    fn switching_the_kind_changes_the_list() {
        let assets = assets();
        let mut b = Browser::new(&assets);
        let mut d = Driver::new();
        d.click(pos2(340.0, 20.0), &mut |ui| {
            b.show(ui, &assets);
        });
        assert!(b.kind == Kind::Sound);
        assert_eq!(names(&b, &assets), ["Musik", "lied"]);
    }
}
