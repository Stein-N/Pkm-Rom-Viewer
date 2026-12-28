//! Start page: all games as covers, sorted by console.

use super::download::State as Pack;
use super::keyart::{Keyarts, SIDE};
use super::theme;
use eframe::egui::{self, Align2, Color32, CornerRadius, Rect, Sense, Stroke, Ui, pos2, vec2};
use pkm_rom_viewer::games::{Info, State, System};
use pkm_rom_viewer::masters::pack;
use std::path::{Path, PathBuf};

/// A cover with two lines of title and one of details below
const CARD: egui::Vec2 = vec2(SIDE, SIDE + 74.0);
const GAP: f32 = 16.0;
const WIDEST: f32 = 7.0 * (SIDE + GAP) - GAP;

#[derive(Default)]
pub struct Home {
    search: String,
    system: Option<System>,
    /// The encrypted game whose explanation is open
    locked: Option<Info>,
}

pub enum Action {
    Open(PathBuf),
    /// Pick a file or a folder
    Choose { folder: bool },
    ShowGames,
    Download,
}

impl Home {
    fn matches(&self, i: &Info) -> bool {
        let hay = format!("{} {} {}", i.title, i.system.label(), i.path.display()).to_lowercase();
        self.system.is_none_or(|s| s == i.system) && self.search.to_lowercase().split_whitespace().all(|w| hay.contains(w))
    }

    /// `pack` is the state of the model pack that can be downloaded, and where it goes.
    pub fn show(&mut self, ui: &mut Ui, games: &[Info], arts: &mut Keyarts, searching: bool, pack: (Pack, &Path)) -> Option<Action> {
        let mut action = None;
        egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            let full = ui.available_width();
            let columns = (((full - 2.0 * 28.0).min(WIDEST) + GAP) / (SIDE + GAP)).floor().max(1.0);
            let width = columns * (SIDE + GAP) - GAP;
            let margin = ((full - width) / 2.0).max(0.0);
            ui.add_space(26.0);
            ui.horizontal_top(|ui| {
                ui.add_space(margin);
                ui.vertical(|ui| {
                    ui.set_width(width);
                    self.top(ui, games, searching, &mut action);
                    let shown: Vec<&Info> = games.iter().filter(|g| self.matches(g)).collect();
                    let offer = pack.0 != Pack::Complete
                        && self.system.is_none_or(|s| s == System::Mobile)
                        && self.search.is_empty();
                    for system in System::ALL {
                        let list: Vec<&Info> = shown.iter().copied().filter(|g| g.system == system).collect();
                        let offer = offer && system == System::Mobile;
                        if list.is_empty() && !offer {
                            continue;
                        }
                        section(ui, system, list.len());
                        ui.spacing_mut().item_spacing = vec2(GAP, GAP);
                        ui.horizontal_wrapped(|ui| {
                            for g in list {
                                if card(ui, g, arts).clicked() {
                                    match g.state {
                                        State::Ready => action = Some(Action::Open(g.path.clone())),
                                        State::Encrypted => self.locked = Some(g.clone()),
                                    }
                                }
                            }
                            if offer && offer_card(ui, pack, arts).clicked() {
                                action = Some(Action::Download);
                            }
                        });
                        ui.add_space(14.0);
                    }
                    if shown.is_empty() && !searching {
                        nothing(ui, games.is_empty());
                    }
                });
            });
            ui.add_space(20.0);
        });
        self.explain(ui, &mut action);
        action
    }

    fn top(&mut self, ui: &mut Ui, games: &[Info], searching: bool, action: &mut Option<Action>) {
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.label(egui::RichText::new("Deine Spiele").font(theme::bold(26.0)).color(Color32::WHITE));
                let locked = games.iter().filter(|g| g.state == State::Encrypted).count();
                let mut text = match games.len() {
                    _ if searching && games.is_empty() => "Spiele werden gesucht …".into(),
                    1 => "1 Spiel".into(),
                    n => format!("{n} Spiele"),
                };
                if locked > 0 {
                    text += &format!("  ·  {locked} davon verschlüsselt");
                }
                ui.label(theme::muted(text).size(13.0));
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let open = egui::containers::menu::MenuButton::from_button(theme::primary("Spiel öffnen").min_size(vec2(120.0, 32.0)));
                open.ui(ui, |ui| {
                    ui.set_min_width(230.0);
                    if ui.button("ROM-Datei (Game Boy, NDS, 3DS) …").clicked() {
                        *action = Some(Action::Choose { folder: false });
                    }
                    if ui.button("Ordner (Switch) …").clicked() {
                        *action = Some(Action::Choose { folder: true });
                    }
                    ui.separator();
                    if ui.button("Ordner „Games“ zeigen").on_hover_text("ROMs in diesem Ordner erscheinen von selbst auf dieser Seite").clicked() {
                        *action = Some(Action::ShowGames);
                    }
                });
                ui.add(egui::TextEdit::singleline(&mut self.search).hint_text("Spiel suchen …").background_color(theme::CARD).desired_width(210.0).margin(egui::Margin::symmetric(10, 7)));
            });
        });
        ui.add_space(12.0);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
            let mut chip = |ui: &mut Ui, system: Option<System>, label: &str, n: usize| {
                let on = self.system == system;
                let text = egui::RichText::new(format!("{label}  {n}")).size(13.0).color(if on { Color32::WHITE } else { theme::MUTED });
                let line = Stroke::new(1.0, if on { theme::ACCENT } else { theme::LINE });
                let fill = if on { theme::ACCENT_DIM } else { theme::PANEL };
                let button = egui::Button::new(text).fill(fill).stroke(line).corner_radius(CornerRadius::same(15));
                if ui.add(button.min_size(vec2(0.0, 30.0))).clicked() {
                    self.system = system;
                }
            };
            chip(ui, None, "Alle", games.len());
            for s in System::ALL {
                let n = games.iter().filter(|g| g.system == s).count();
                if n > 0 {
                    chip(ui, Some(s), s.label(), n);
                }
            }
        });
        ui.add_space(16.0);
    }

    /// Why an encrypted game does not open
    fn explain(&mut self, ui: &Ui, action: &mut Option<Action>) {
        let Some(g) = &self.locked else { return };
        let mut close = false;
        let frame = theme::overlay().fill(theme::PANEL).inner_margin(20);
        let window = egui::Modal::new(egui::Id::unique("locked")).frame(frame).show(ui.ctx(), |ui| {
            ui.set_width(470.0);
            ui.label(theme::title(format!("{} ist verschlüsselt", g.title)));
            ui.add_space(4.0);
            ui.label("Der Inhalt dieser Datei lässt sich nur mit den Schlüsseln einer Konsole lesen. Die bringt der Viewer nicht mit.");
            ui.add_space(4.0);
            ui.label("Lies dein Spiel noch einmal aus und wähle dabei die entschlüsselte Ausgabe (CIA, 3DS oder CXI). Lege die neue Datei in den Ordner „Games/3ds“, dann öffnet sie sich wie die anderen Spiele.");
            ui.add_space(8.0);
            ui.label(theme::heading("DATEI"));
            ui.add(egui::Label::new(theme::muted(g.path.display().to_string())).wrap().selectable(true));
            ui.add_space(12.0);
            ui.horizontal(|ui| {
                let size = vec2((ui.available_width() - 8.0) / 2.0, 32.0);
                if ui.add(theme::primary("Ordner „Games“ zeigen").min_size(size)).clicked() {
                    *action = Some(Action::ShowGames);
                    close = true;
                }
                close |= ui.add(egui::Button::new("Schließen").min_size(size)).clicked();
            });
        });
        if close || window.should_close() {
            self.locked = None;
        }
    }
}

fn section(ui: &mut Ui, system: System, count: usize) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 30.0), Sense::hover());
    console(ui.painter(), system, Rect::from_center_size(pos2(rect.left() + 12.0, rect.center().y), vec2(24.0, 22.0)));
    let p = ui.painter();
    let name = p.text(pos2(rect.left() + 34.0, rect.center().y), Align2::LEFT_CENTER, system.label(), theme::bold(17.0), Color32::WHITE);
    let n = p.text(pos2(name.right() + 10.0, rect.center().y + 1.0), Align2::LEFT_CENTER, count.to_string(), egui::FontId::proportional(13.0), theme::MUTED);
    p.hline(n.right() + 14.0..=rect.right(), rect.center().y + 1.0, Stroke::new(1.0, theme::LINE));
    ui.add_space(6.0);
}

/// Small drawing of the console
fn console(p: &egui::Painter, system: System, area: Rect) {
    let c = area.center();
    let line = Stroke::new(1.6, theme::MUTED);
    let shape = |x: f32, y: f32, w: f32, h: f32, r: u8| {
        p.rect_stroke(Rect::from_center_size(c + vec2(x, y), vec2(w, h)), CornerRadius::same(r), line, egui::StrokeKind::Middle);
    };
    match system {
        System::Gb => {
            shape(0.0, 0.0, 13.0, 21.0, 2);
            p.rect_filled(Rect::from_center_size(c - vec2(0.0, 4.5), vec2(8.0, 7.0)), 0.5, theme::MUTED);
            p.circle_filled(c + vec2(-2.5, 4.5), 1.4, theme::MUTED);
            p.circle_filled(c + vec2(2.5, 3.5), 1.1, theme::MUTED);
        }
        System::Gba => {
            shape(0.0, 0.0, 23.0, 13.0, 5);
            p.rect_filled(Rect::from_center_size(c, vec2(10.0, 7.0)), 0.5, theme::MUTED);
            p.circle_filled(c - vec2(8.0, 0.0), 1.3, theme::MUTED);
            p.circle_filled(c + vec2(8.0, 0.0), 1.3, theme::MUTED);
        }
        System::Ds | System::N3ds => {
            shape(0.0, -5.0, 18.0, 9.0, 2);
            shape(0.0, 5.0, 18.0, 9.0, 2);
            // The upper screen of the 3DS is wider.
            let wide = if system == System::N3ds { 13.0 } else { 8.0 };
            for (y, w) in [(-5.0, wide), (5.0, 8.0)] {
                p.rect_filled(Rect::from_center_size(c + vec2(0.0, y), vec2(w, 4.0)), 0.5, theme::MUTED);
            }
        }
        System::Switch | System::Switch2 => {
            shape(0.0, 0.0, 23.0, 13.0, 4);
            let screen = if system == System::Switch2 { 14.0 } else { 12.0 };
            p.rect_filled(Rect::from_center_size(c, vec2(screen, 9.0)), 1.0, theme::MUTED);
        }
        System::Mobile => {
            shape(0.0, 0.0, 11.0, 20.0, 2);
            p.circle_filled(c + vec2(0.0, 7.0), 1.2, theme::MUTED);
        }
    }
}

/// Room for a card, painted if it is visible. `None` if it is scrolled away.
fn place(ui: &mut Ui, label: &str) -> (Rect, egui::Response, bool) {
    let (rect, resp) = ui.allocate_exact_size(CARD, Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
    let on = resp.hovered() || resp.has_focus();
    if ui.is_rect_visible(rect) {
        let line = Stroke::new(1.0, if on { theme::ACCENT } else { theme::LINE });
        ui.painter().rect(rect, CornerRadius::same(10), if on { theme::CARD } else { theme::PANEL }, line, egui::StrokeKind::Inside);
    }
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    let visible = ui.is_rect_visible(rect);
    (rect, resp, visible)
}

fn texts(ui: &Ui, rect: Rect, title: &str, detail: &str, color: Color32) {
    let (left, width) = (rect.left() + 12.0, rect.width() - 24.0);
    let mut job = egui::text::LayoutJob::simple(title.to_owned(), theme::bold(14.0), Color32::WHITE, width);
    job.wrap.max_rows = 2;
    let text = ui.painter().layout_job(job);
    ui.painter().galley(pos2(left, rect.top() + SIDE + 7.0), text, Color32::WHITE);
    ui.painter().text(pos2(left, rect.bottom() - 9.0), Align2::LEFT_BOTTOM, detail, egui::FontId::proportional(12.0), color);
}

const TOP: CornerRadius = CornerRadius { nw: 9, ne: 9, sw: 0, se: 0 };

fn cover(rect: Rect) -> Rect {
    Rect::from_min_size(rect.min + vec2(1.0, 1.0), vec2(SIDE - 2.0, SIDE - 2.0))
}

fn card(ui: &mut Ui, g: &Info, arts: &mut Keyarts) -> egui::Response {
    let (rect, resp, visible) = place(ui, &format!("{}, {}", g.title, g.system.label()));
    if visible {
        let locked = g.state == State::Encrypted;
        arts.paint(ui, &g.path, &g.title, cover(rect), TOP, locked);
        let year = g.year.map(|y| y.to_string()).unwrap_or_default();
        let (detail, color) = if locked { ("Verschlüsselt".to_owned(), theme::ERROR) } else { (year, theme::MUTED) };
        if locked {
            lock(ui.painter(), cover(rect).center());
        }
        texts(ui, rect, &g.title, &detail, color);
    }
    resp.on_hover_text(g.path.display().to_string())
}

fn lock(p: &egui::Painter, c: egui::Pos2) {
    p.circle_filled(c, 24.0, Color32::from_black_alpha(170));
    p.rect_filled(Rect::from_center_size(c + vec2(0.0, 5.0), vec2(20.0, 14.0)), 3.0, theme::ERROR);
    let bow = Rect::from_center_size(c + vec2(0.0, -4.0), vec2(12.0, 14.0));
    let p = p.with_clip_rect(Rect::everything_above(c.y - 1.0));
    p.rect_stroke(bow, CornerRadius::same(6), Stroke::new(2.5, theme::ERROR), egui::StrokeKind::Middle);
}

fn offer_card(ui: &mut Ui, (state, dir): (Pack, &Path), arts: &mut Keyarts) -> egui::Response {
    let title = "Pokémon Masters EX";
    let detail = if state == Pack::Missing { "Herunterladen …" } else { "Download fortsetzen …" };
    let (rect, resp, visible) = place(ui, &format!("{title}, {detail}"));
    if visible {
        arts.paint(ui, dir, title, cover(rect), TOP, true);
        texts(ui, rect, title, detail, theme::ACCENT);
    }
    resp.on_hover_text(format!("Fan-Paket mit {}, gefragt wird vorher", pack::SIZE))
}

fn nothing(ui: &mut Ui, first: bool) {
    ui.add_space(30.0);
    ui.vertical_centered(|ui| {
        if first {
            ui.label(theme::title("Noch keine Spiele"));
            ui.label(theme::muted("Lege Game-Boy- und NDS-ROMs, entschlüsselte 3DS-ROMs oder entpackte Switch-Spiele in den Ordner „Games“ oder ziehe sie in dieses Fenster.").size(13.0));
        } else {
            ui.label(theme::muted("Kein Spiel passt zu dieser Suche.").size(13.0));
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::testing::Driver;

    fn game(title: &str, system: System, state: State) -> Info {
        Info { path: format!("missing/{title}.nds").into(), title: title.into(), system, code: String::new(), year: Some(2010), state }
    }

    #[test]
    fn covers_open_games_and_explain_locked_ones() {
        let games = [game("Schwarz", System::Ds, State::Ready), game("X", System::N3ds, State::Encrypted)];
        let (mut home, mut arts, mut d) = (Home::default(), Keyarts::new(), Driver::wide());
        let mut opened = Vec::new();
        let mut show = |home: &mut Home, d: &mut Driver, at| {
            d.click(at, &mut |ui| {
                if let Some(Action::Open(p)) = home.show(ui, &games, &mut arts, false, (Pack::Complete, Path::new("p"))) {
                    opened.push(p);
                }
            });
        };
        // The first cover of the first section, then the one below
        show(&mut home, &mut d, pos2(140.0, 260.0));
        assert!(home.locked.is_none());
        show(&mut home, &mut d, pos2(140.0, 590.0));
        assert_eq!(home.locked.as_ref().map(|g| g.title.as_str()), Some("X"));
        assert_eq!(opened, [games[0].path.clone()]);
    }

    #[test]
    fn games_are_found_by_name_and_console() {
        let g = game("Pokémon Schwarze Edition", System::Ds, State::Ready);
        let find = |search: &str, system| Home { search: search.into(), system, locked: None }.matches(&g);
        assert!(find("schwarz", None) && find("ds edition", Some(System::Ds)));
        assert!(!find("weiß", None) && !find("", Some(System::Switch)));
    }
}
