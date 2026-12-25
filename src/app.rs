//! Application state, background loading and window layout.

use crate::ui::amount;
use crate::ui::browser::Browser;
use crate::ui::download::{Download, State};
use crate::ui::model_view::{Action, ModelView};
use crate::ui::sound_view::SoundView;
use crate::ui::texture_view::TextureView;
use crate::ui::theme;
use crate::ui::world_view::{self, WorldView};
use eframe::egui::{self, Ui};
use pkm_rom_viewer::audio::Sound;
use pkm_rom_viewer::batch::{self, Progress, Summary};
use pkm_rom_viewer::export;
use pkm_rom_viewer::library::{self, Kind, LoadedModel, Source};
use pkm_rom_viewer::masters::{pack, source::is_pack};
use pkm_rom_viewer::scene::Texture;
use pkm_rom_viewer::world::World;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::Ordering::Relaxed;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Instant;

/// `pkm-rom-viewer [game] [--select <name>] [--clip <name>] [--place <name>] [--export <group> <folder>] [--download] [--screenshot <png>]`
#[derive(Default)]
pub struct Args {
    game: Option<PathBuf>,
    select: Option<String>,
    clip: Option<String>,
    place: Option<String>,
    export: Option<(String, PathBuf)>,
    /// Shows the question about the model pack
    download: bool,
    screenshot: Option<PathBuf>,
}

impl Args {
    pub fn parse(mut it: impl Iterator<Item = String>) -> Self {
        let mut a = Self::default();
        while let Some(s) = it.next() {
            match s.as_str() {
                "--select" => a.select = it.next(),
                "--clip" => a.clip = it.next(),
                "--place" => a.place = it.next(),
                "--export" => a.export = it.next().zip(it.next().map(Into::into)),
                "--download" => a.download = true,
                "--screenshot" => a.screenshot = it.next().map(Into::into),
                _ => a.game = Some(s.into()),
            }
        }
        a
    }
}

enum Loaded {
    Game(Box<dyn Source>),
    Model(Box<LoadedModel>, usize),
    Textures(Vec<Texture>),
    Sound(Sound),
    World(Box<World>, usize),
    /// Finished background work without a view
    Done(String),
}

struct Reply {
    job: u64,
    asset: usize,
    result: Result<Loaded, String>,
}

struct Game {
    path: PathBuf,
    source: Arc<dyn Source>,
    browser: Browser,
}

/// An export of many models, independent of what is being viewed.
struct Batch {
    kind: Kind,
    total: usize,
    progress: Arc<Progress>,
    rx: Receiver<Result<Summary, String>>,
    result: Option<Result<Summary, String>>,
}

#[derive(Clone, Copy, PartialEq)]
enum View {
    Empty,
    Model,
    Texture,
    Sound,
    World,
}

pub struct App {
    games: Vec<PathBuf>,
    game: Option<Game>,
    view: View,
    models: ModelView,
    textures: TextureView,
    sounds: SoundView,
    worlds: WorldView,
    tx: Sender<Reply>,
    rx: Receiver<Reply>,
    /// Number of the latest request; older replies are ignored.
    job: u64,
    busy: Option<(String, Instant)>,
    toast: Option<(String, bool, Instant)>,
    batch: Option<Batch>,
    download: Download,
    args: Args,
    frames_idle: u32,
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>, args: Args) -> Self {
        theme::apply(&cc.egui_ctx);
        let state = cc.wgpu_render_state.as_ref().expect("the wgpu renderer is always enabled");
        let (tx, rx) = channel();
        let mut app = Self {
            games: find_games(),
            game: None,
            view: View::Empty,
            models: ModelView::new(state),
            textures: TextureView::default(),
            sounds: SoundView::new(),
            worlds: WorldView::new(),
            tx,
            rx,
            job: 0,
            busy: None,
            toast: None,
            batch: None,
            download: Download::new(pack_folder()),
            args,
            frames_idle: 0,
        };
        if let Some(p) = app.args.game.clone() {
            app.open(&cc.egui_ctx, p);
        }
        if app.args.download {
            app.download.ask();
        }
        app
    }

    /// Runs `work` on a background thread. Damaged files must never take
    /// down the viewer, so panics are reported like errors.
    fn spawn(
        &mut self, ctx: &egui::Context, label: String, asset: usize,
        work: impl FnOnce() -> anyhow::Result<Loaded> + Send + 'static,
    ) {
        self.job += 1;
        self.busy = Some((label, Instant::now()));
        let (job, tx, ctx) = (self.job, self.tx.clone(), ctx.clone());
        std::thread::spawn(move || {
            let result = match std::panic::catch_unwind(std::panic::AssertUnwindSafe(work)) {
                Ok(r) => r.map_err(|e| format!("{e:#}")),
                Err(_) => Err("Die Datei ist beschädigt oder wird nicht unterstützt.".into()),
            };
            let _ = tx.send(Reply { job, asset, result });
            ctx.request_repaint();
        });
    }

    fn open(&mut self, ctx: &egui::Context, path: PathBuf) {
        self.sounds.clear();
        self.models.clear();
        self.worlds.clear();
        self.view = View::Empty;
        self.game = None;
        if !self.games.contains(&path) {
            self.games.push(path.clone());
        }
        let p = path.clone();
        self.args.game = Some(path);
        self.spawn(ctx, "Spiel wird eingelesen …".into(), 0, move || Ok(Loaded::Game(library::open(&p)?)));
    }

    fn load(&mut self, ctx: &egui::Context, asset: usize, variant: usize) {
        let Some(g) = &self.game else { return };
        let source = g.source.clone();
        let a = &source.assets()[asset];
        let (kind, label) = (a.kind, format!("{} wird geladen …", a.name));
        self.sounds.stop();
        self.spawn(ctx, label, asset, move || {
            Ok(match kind {
                Kind::Model => Loaded::Model(Box::new(source.load_model(asset, variant)?), variant),
                Kind::Texture => Loaded::Textures(source.load_textures(asset)?),
                Kind::Sound => Loaded::Sound(source.load_sound(asset)?),
                Kind::World => Loaded::World(Box::new(source.load_world(asset, variant)?), variant),
            })
        });
    }

    fn export(&mut self, ctx: &egui::Context, model: Arc<LoadedModel>, name: &str) {
        let Some(scale) = self.game.as_ref().map(|g| g.source.unit()) else { return };
        let file = batch::file_name(name);
        let dialog = rfd::FileDialog::new().set_file_name(format!("{file}.glb")).add_filter("glTF (GLB)", &["glb"]);
        let Some(path) = dialog.save_file() else { return };
        self.spawn(ctx, format!("{name} wird exportiert …"), 0, move || {
            let node = path.file_stem().map_or(file.clone(), |s| s.to_string_lossy().into_owned());
            let out = export::glb(&model, &node, scale)?;
            std::fs::write(&path, &out.glb)?;
            let mut text = format!(
                "Exportiert: {} ({} Animationen, {:.1} MB)",
                path.display(),
                out.animations,
                out.glb.len() as f32 / 1e6
            );
            for n in &out.notes {
                text += &format!("\nHinweis: {n}");
            }
            Ok(Loaded::Done(text))
        });
    }

    fn export_many(&mut self, ctx: &egui::Context, list: Vec<usize>, variant: usize, folder: Option<PathBuf>) {
        let Some(source) = self.game.as_ref().map(|g| g.source.clone()) else { return };
        if self.batch.as_ref().is_some_and(|b| b.result.is_none()) {
            self.toast = Some(("Es läuft bereits ein Export.".into(), true, Instant::now()));
            return;
        }
        let Some(kind) = list.first().map(|&i| source.assets()[i].kind) else { return };
        let title = format!("Zielordner für {} wählen", amount(kind, list.len()));
        let Some(folder) = folder.or_else(|| rfd::FileDialog::new().set_title(title).pick_folder()) else { return };
        let progress = Arc::new(Progress::default());
        let (tx, rx) = channel();
        self.batch = Some(Batch { kind, total: list.len(), progress: progress.clone(), rx, result: None });
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let result = batch::export(&*source, &list, variant, &folder, &progress);
            let _ = tx.send(result.map_err(|e| format!("{e:#}")));
            ctx.request_repaint();
        });
    }

    /// Progress and outcome of an export of many models.
    fn batch_bar(&mut self, ui: &mut Ui) {
        let Some(b) = &mut self.batch else { return };
        if b.result.is_none() {
            b.result = b.rx.try_recv().ok();
        }
        let mut close = false;
        let line = egui::Stroke::new(1.0, theme::LINE);
        let frame = theme::panel(theme::PANEL, 0).inner_margin(egui::Margin::symmetric(16, 10)).stroke(line);
        egui::Panel::bottom("batch").show_separator_line(false).frame(frame).show(ui, |ui| match &b.result {
            None => {
                ui.horizontal(|ui| {
                    let (done, stop) = (b.progress.done.load(Relaxed), b.progress.cancel.load(Relaxed));
                    let size = b.progress.bytes.load(Relaxed) as f32 / 1e6;
                    let verb = match b.kind {
                        _ if stop => "Wird abgebrochen",
                        Kind::Texture => "Texturen werden exportiert",
                        Kind::World => "Karten werden exportiert",
                        _ => "Modelle werden exportiert",
                    };
                    // A single open world takes minutes and consists of many files.
                    let files = b.progress.files.load(Relaxed);
                    let files = if b.kind == Kind::World { format!("  ·  {files} Dateien") } else { String::new() };
                    ui.label(format!("{verb} … {done} von {}{files}  ·  {size:.1} MB", b.total));
                    let width = (ui.available_width() - 110.0).max(60.0);
                    ui.add(egui::ProgressBar::new(done as f32 / b.total.max(1) as f32).desired_width(width).desired_height(8.0));
                    if ui.add_enabled(!stop, egui::Button::new("Abbrechen")).clicked() {
                        b.progress.cancel.store(true, Relaxed);
                    }
                });
                ui.ctx().request_repaint_after(std::time::Duration::from_millis(100));
            }
            Some(result) => {
                ui.horizontal(|ui| {
                    match result {
                        Ok(s) => ui.label(outcome(s, b.kind, b.total)),
                        Err(e) => ui.colored_label(theme::ERROR, e),
                    };
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        close = ui.button("Schließen").clicked();
                        if let Some(s) = result.as_ref().ok().filter(|s| s.written > 0)
                            && ui.button("Ordner öffnen").on_hover_text(s.dir.display().to_string()).clicked()
                        {
                            open_folder(&s.dir);
                        }
                    });
                });
                if let Ok(s) = result
                    && !(s.failed.is_empty() && s.notes.is_empty())
                {
                    egui::ScrollArea::vertical().max_height(110.0).auto_shrink([false, true]).show(ui, |ui| {
                        for (name, why) in &s.failed {
                            ui.colored_label(theme::ERROR, format!("{name}: {why}"));
                        }
                        for (note, n) in &s.notes {
                            let models = amount(b.kind, *n);
                            ui.label(theme::muted(format!("Hinweis ({models}): {note}")));
                        }
                    });
                }
            }
        });
        if close {
            self.batch = None;
        }
    }

    fn receive(&mut self, ctx: &egui::Context) {
        while let Ok(r) = self.rx.try_recv() {
            if r.job != self.job {
                continue;
            }
            self.busy = None;
            let loaded = match r.result {
                Ok(l) => l,
                Err(e) => {
                    self.toast = Some((e, true, Instant::now()));
                    continue;
                }
            };
            if let Loaded::Game(source) = loaded {
                let browser = Browser::new(source.assets());
                let path = self.args.game.clone().unwrap_or_default();
                self.game = Some(Game { path, source: source.into(), browser });
                self.apply_selection(ctx);
                if let Some((group, folder)) = self.args.export.take() {
                    let Some(g) = &mut self.game else { continue };
                    let of = |kind| -> Vec<usize> {
                        let assets = g.source.assets().iter().enumerate();
                        assets.filter(|(_, a)| a.kind == kind && a.group == group).map(|(i, _)| i).collect()
                    };
                    let kinds = [Kind::Model, Kind::Texture, Kind::World];
                    let list = kinds.into_iter().map(of).find(|l| !l.is_empty()).unwrap_or_default();
                    g.browser.marked.extend(&list);
                    self.export_many(ctx, list, 0, Some(folder));
                }
                continue;
            }
            if let Loaded::Done(text) = loaded {
                self.toast = Some((text, false, Instant::now()));
                continue;
            }
            let Some(g) = &self.game else { continue };
            let a = &g.source.assets()[r.asset];
            match loaded {
                Loaded::Model(m, variant) => {
                    self.models.set(*m, a.name.clone(), a.path.clone(), variant);
                    if let Some(c) = self.args.clip.take() {
                        self.models.play_clip(&c);
                    }
                    self.view = View::Model;
                }
                Loaded::Textures(t) => {
                    self.textures.set(ctx, a.name.clone(), t, g.source.platform() == "Nintendo DS");
                    self.view = View::Texture;
                }
                Loaded::Sound(s) => {
                    self.sounds.set(a.name.clone(), a.group.clone(), s);
                    self.view = View::Sound;
                }
                Loaded::World(w, variant) => {
                    self.worlds.set(*w, a.path.clone(), variant);
                    if let Some(p) = self.args.place.take() {
                        self.worlds.visit(&p);
                    }
                    self.view = View::World;
                }
                Loaded::Game(_) | Loaded::Done(_) => {}
            }
        }
    }

    fn apply_selection(&mut self, ctx: &egui::Context) {
        let (Some(s), Some(g)) = (self.args.select.take(), &mut self.game) else { return };
        let assets = g.source.assets();
        if let Some(i) = assets.iter().position(|a| a.name.contains(&s) || a.path.contains(&s)) {
            g.browser.select(assets, i);
            self.load(ctx, i, 0);
        }
    }

    fn header(&mut self, ui: &mut Ui) {
        ui.horizontal_centered(|ui| {
            ui.label(egui::RichText::new("Pkm ROM Viewer").size(15.0).strong());
            ui.add_space(8.0);
            let current = match &self.game {
                Some(g) => format!("{}  ·  {}", g.source.title(), g.source.platform()),
                None => "Spiel wählen".into(),
            };
            let mut chosen = None;
            egui::ComboBox::from_id_salt("games").selected_text(current).width(300.0).show_ui(ui, |ui| {
                for p in &self.games {
                    let on = self.game.as_ref().is_some_and(|g| g.path == *p);
                    if ui.selectable_label(on, display_name(p)).clicked() {
                        chosen = Some(p.clone());
                    }
                }
                if self.games.is_empty() {
                    ui.label(theme::muted("Noch keine Spiele gefunden"));
                }
                ui.separator();
                if ui.add_enabled(!self.download.is_running(), egui::Button::selectable(false, self.download.label())).clicked() {
                    self.download.ask();
                }
            });
            chosen = chosen.or(open_buttons(ui));
            if let Some(p) = chosen {
                self.open(ui.ctx(), p);
            }
            if let Some((label, since)) = &self.busy {
                // Avoid flicker for quick loads.
                if since.elapsed().as_millis() > 150 {
                    ui.add_space(10.0);
                    ui.spinner();
                    ui.label(theme::muted(label));
                }
                ui.ctx().request_repaint();
            }
        });
    }

    fn welcome(&mut self, ui: &mut Ui) {
        let mut chosen = None;
        ui.vertical_centered(|ui| {
            ui.add_space(ui.available_height() * 0.24);
            ui.label(egui::RichText::new("Modelle, Texturen, Animationen und Sounds ansehen").size(22.0).strong());
            ui.label(theme::muted("NDS-ROM (.nds), entschlüsselte 3DS-ROM (.cia, .3ds) oder entpackten Switch-Ordner öffnen, auch per Drag & Drop"));
            ui.add_space(20.0);
            let entry = |ui: &mut Ui, title: &str, detail: &str| {
                let mut job = egui::text::LayoutJob::default();
                let part = |size, color| egui::TextFormat::simple(egui::FontId::proportional(size), color);
                job.append(&format!("{title}\n"), 0.0, part(15.0, theme::TEXT));
                job.append(detail, 0.0, part(12.0, theme::MUTED));
                ui.add(egui::Button::new(job).min_size(egui::vec2(420.0, 56.0))).clicked()
            };
            for p in &self.games {
                if entry(ui, &display_name(p), library::platform_of(p)) {
                    chosen = Some(p.clone());
                }
            }
            // Updates of a complete pack are in the menu at the top.
            let state = self.download.state();
            if state != State::Complete && !self.download.is_running() {
                let detail = if state == State::Missing { pack::SIZE } else { "Ein Teil der Modelle fehlt noch" };
                if entry(ui, self.download.label(), detail) {
                    self.download.ask();
                }
            }
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                ui.add_space((ui.available_width() - 235.0).max(0.0) / 2.0);
                chosen = chosen.take().or(open_buttons(ui));
            });
        });
        if let Some(p) = chosen {
            self.open(ui.ctx(), p);
        }
    }

    fn show_toast(&mut self, ui: &Ui) {
        let Some((text, error, since)) = &self.toast else { return };
        let life = if *error { 10 } else { 4 };
        if text.is_empty() || since.elapsed().as_secs() >= life {
            self.toast = None;
            return;
        }
        egui::Area::new(egui::Id::unique("toast"))
            .order(egui::Order::Foreground)
            .anchor(egui::Align2::CENTER_TOP, [0.0, 60.0])
            .interactable(false)
            .show(ui.ctx(), |ui| {
                theme::overlay().show(ui, |ui| {
                    ui.set_max_width(620.0);
                    let color = if *error { theme::ERROR } else { theme::TEXT };
                    ui.colored_label(color, text);
                });
            });
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(500));
    }

    /// Saves the window to a file once everything has loaded, then exits.
    fn screenshot(&mut self, ctx: &egui::Context) {
        let Some(path) = self.args.screenshot.clone() else { return };
        ctx.request_repaint();
        if self.busy.is_none() && self.batch.as_ref().is_none_or(|b| b.result.is_some()) {
            self.frames_idle += 1;
            if self.frames_idle == 60 {
                let close = ctx.clone();
                ctx.request_screenshot(move |img| {
                    let px = img.pixels().iter().flat_map(|c| c.to_array()).collect();
                    let [w, h] = img.resolution().map(|v| v as u32);
                    if let Some(i) = image::RgbaImage::from_raw(w, h, px) {
                        let _ = i.save(&path);
                    }
                    close.send_viewport_cmd(egui::ViewportCommand::Close);
                });
            }
        }
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut Ui, frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.receive(&ctx);
        if let Some(p) = ctx.input(|i| i.raw.dropped_files.first().map(|f| f.path().to_path_buf())) {
            self.open(&ctx, p);
        }
        let line = egui::Stroke::new(1.0, theme::LINE);
        let header = theme::panel(theme::PANEL, 0).inner_margin(egui::Margin::symmetric(16, 0)).stroke(line);
        egui::Panel::top("header").exact_size(50.0).show_separator_line(false).frame(header).show(ui, |ui| self.header(ui));

        self.batch_bar(ui);
        let running = self.download.is_running();
        let wanted = self.download.bar(ui);
        // Also what an interrupted download left can be viewed.
        let dir = &self.download.dir;
        if running && !self.download.is_running() && is_pack(dir) && !self.games.contains(dir) {
            self.games.push(dir.clone());
        }
        if let Some(p) = wanted {
            self.open(&ctx, p);
        }
        self.download.window(ui);

        let mut picked = None;
        let mut marked = None;
        if let Some(g) = &mut self.game {
            egui::Panel::left("browser").default_size(330.0).size_range(260.0..=560.0).frame(theme::panel(theme::PANEL, 12)).show(
                ui,
                |ui| picked = g.browser.show(ui, g.source.assets()),
            );
            marked = g.browser.export.take();
        }
        if let Some(i) = picked {
            self.load(&ctx, i, 0);
        }
        if let Some(models) = marked {
            self.export_many(&ctx, models, 0, None);
        }

        let mut action = None;
        let mut world_action = None;
        let mut message = None;
        if matches!(self.view, View::Model | View::Texture | View::World) {
            let side = egui::Panel::right("details").default_size(330.0).size_range(260.0..=560.0);
            side.frame(theme::panel(theme::PANEL, 12)).show(ui, |ui| match self.view {
                View::Model => action = self.models.show_side(ui),
                View::World => world_action = self.worlds.show_side(ui),
                _ => message = self.textures.show_side(ui),
            });
        }
        egui::CentralPanel::default().frame(theme::panel(theme::BG, 0)).show(ui, |ui| match self.view {
            View::Empty if self.game.is_none() && self.busy.is_none() => self.welcome(ui),
            View::Empty => {
                let text = if self.busy.is_some() { "" } else { "Wähle links ein Modell, eine Textur, einen Sound oder eine Karte." };
                ui.centered_and_justified(|ui| ui.label(theme::muted(text)));
            }
            View::Model => {
                if let Some(state) = frame.wgpu_render_state() {
                    action = action.take().or(self.models.show(ui, state));
                }
            }
            View::World => {
                if let Some(state) = frame.wgpu_render_state() {
                    world_action = world_action.take().or(self.worlds.show(ui, state));
                }
            }
            View::Texture => self.textures.show(ui),
            View::Sound => message = self.sounds.show(ui),
        });
        let action = match world_action {
            Some(world_view::Action::Variant(v)) => Some(Action::Variant(v)),
            Some(world_view::Action::Message(m)) => Some(Action::Message(m)),
            Some(world_view::Action::Export(v)) => {
                if let Some(i) = self.game.as_ref().and_then(|g| g.browser.selected) {
                    self.export_many(&ctx, vec![i], v, None);
                }
                None
            }
            None => action,
        };
        match action {
            Some(Action::Variant(v)) => {
                if let Some(i) = self.game.as_ref().and_then(|g| g.browser.selected) {
                    self.load(&ctx, i, v);
                }
            }
            Some(Action::OpenTexture(i)) => {
                if let Some(t) = self.models.texture(i) {
                    let pixels = self.game.as_ref().is_some_and(|g| g.source.platform() == "Nintendo DS");
                    self.textures.set(&ctx, t.name.clone(), vec![t], pixels);
                    self.view = View::Texture;
                }
            }
            Some(Action::Export(model, name)) => self.export(&ctx, model, &name),
            Some(Action::Message(m)) => message = Some(m),
            None => {}
        }
        if let Some(m) = message {
            self.toast = Some((m.clone(), m.starts_with("Fehler"), Instant::now()));
        }
        self.show_toast(ui);
        self.screenshot(&ctx);
    }
}

fn outcome(s: &Summary, kind: Kind, total: usize) -> String {
    let head = if s.cancelled { "Export abgebrochen" } else { "Export fertig" };
    let failed = if s.failed.is_empty() { String::new() } else { format!(", {} fehlgeschlagen", s.failed.len()) };
    let (what, parts) = match kind {
        Kind::Texture => ("Texturen", "Bilder"),
        Kind::World => ("Karten", "Dateien"),
        _ => ("Modellen", "Dateien"),
    };
    let files = if s.files > s.written { format!(" als {} {parts}", s.files) } else { String::new() };
    format!("{head}: {} von {total} {what}{files} gespeichert{failed}", s.written)
}

fn open_folder(dir: &Path) {
    let program = if cfg!(windows) { "explorer" } else if cfg!(target_os = "macos") { "open" } else { "xdg-open" };
    let _ = std::process::Command::new(program).arg(dir).spawn();
}

fn open_buttons(ui: &mut Ui) -> Option<PathBuf> {
    let mut path = None;
    if ui.button("ROM öffnen …").clicked() {
        path = rfd::FileDialog::new()
            .add_filter("NDS- und 3DS-ROMs", &["nds", "srl", "cia", "3ds", "cci", "cxi", "app"])
            .pick_file();
    }
    if ui.button("Switch-Ordner …").clicked() {
        path = rfd::FileDialog::new().pick_folder();
    }
    path
}

fn display_name(p: &Path) -> String {
    let info = std::fs::read_to_string(p.join("info.txt")).unwrap_or_default();
    let name = info.lines().find_map(|l| l.strip_prefix("Name:")).map(|n| n.trim().to_owned());
    name.unwrap_or_else(|| p.file_stem().map_or_else(|| p.display().to_string(), |n| tidy(&n.to_string_lossy())))
}

/// "000400000011C400 Name (CTR-P-ECRA) (W) (v3.3.0).standard" -> "Name (W) (v3.3.0)"
fn tidy(stem: &str) -> String {
    let stem = stem.trim_end_matches(".standard").trim_end_matches("-decrypted").replace('_', " ");
    let words = stem.split(' ').filter(|w| {
        let title_id = w.len() == 16 && w.bytes().all(|b| b.is_ascii_hexdigit());
        !title_id && !w.starts_with("(CTR-")
    });
    words.collect::<Vec<_>>().join(" ")
}

/// The working directory and folders near the program, its own one first
fn bases() -> Vec<PathBuf> {
    let exe = std::env::current_exe().ok();
    let near = exe.iter().flat_map(|e| e.ancestors().skip(1).take(4)).map(Path::to_path_buf);
    std::env::current_dir().into_iter().chain(near).collect()
}

fn pack_folder() -> PathBuf {
    let bases = bases();
    // The working directory can be anywhere, the program's folder is known.
    let program = bases.get(1).or(bases.first()).cloned().unwrap_or_default();
    pack::place(&bases, &program)
}

/// Looks for `roms` folders and the model pack.
fn find_games() -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = Vec::new();
    for base in bases() {
        for g in library::discover(&base.join("roms")) {
            let g = g.canonicalize().map(simplify).unwrap_or(g);
            if !found.contains(&g) {
                found.push(g);
            }
        }
    }
    found.extend(Some(pack_folder()).filter(|p| is_pack(p)));
    found
}

/// Drops the `\\?\` prefix Windows adds to canonical paths.
fn simplify(p: PathBuf) -> PathBuf {
    p.to_str().and_then(|s| s.strip_prefix(r"\\?\")).map_or(p.clone(), PathBuf::from)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn game_names_are_tidy() {
        assert_eq!(tidy("000400000011C400 Omega Ruby (CTR-P-ECRA) (W) (v3.3.0).standard"), "Omega Ruby (W) (v3.3.0)");
        assert_eq!(tidy("Pokemon_Black"), "Pokemon Black");
    }
}
