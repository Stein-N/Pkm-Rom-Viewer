//! Application state, background loading and window layout.

use crate::ui::{Output, amount};
use crate::ui::browser::Browser;
use crate::ui::download::{Download, State};
use crate::ui::keyart::{self, Keyarts};
use crate::ui::model_view::{Action, ModelView};
use crate::ui::setup::{Answer, Setup};
use crate::ui::sound_view::SoundView;
use crate::ui::texture_view::TextureView;
use crate::ui::theme;
use crate::ui::update::Update;
use crate::ui::world_view::{self, WorldView};
use eframe::egui::{self, Ui};
use pkm_rom_viewer::audio::Sound;
use pkm_rom_viewer::batch::{self, Progress, Summary};
use pkm_rom_viewer::export;
use pkm_rom_viewer::folders::{self, Folders, Stored};
use pkm_rom_viewer::library::{self, Kind, LoadedModel, Source};
use pkm_rom_viewer::masters::{pack, source::is_pack};
use pkm_rom_viewer::scene::Texture;
use pkm_rom_viewer::world::World;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::Ordering::Relaxed;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Instant;

/// `pkm-rom-viewer [game] [--select <name>] [--clip <name>] [--place <name>] [--export <group>] [--download] [--folder <folder>] [--screenshot <png>]`
#[derive(Default)]
#[cfg_attr(test, derive(Debug, PartialEq))]
pub struct Args {
    game: Option<PathBuf>,
    select: Option<String>,
    clip: Option<String>,
    place: Option<String>,
    export: Option<String>,
    /// Shows the question about the model pack
    download: bool,
    /// Used for this start instead of the chosen place
    folder: Option<PathBuf>,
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
                "--export" => a.export = it.next(),
                "--download" => a.download = true,
                "--folder" => a.folder = it.next().map(Into::into),
                "--screenshot" => a.screenshot = it.next().map(Into::into),
                _ => a.game = Some(s.into()),
            }
        }
        a
    }

    /// Continues with the same folder and game after an update.
    fn again(&self) -> Vec<String> {
        let text = |p: &Option<PathBuf>| p.as_ref().and_then(|p| Some(p.to_str()?.to_owned()));
        let folder = text(&self.folder).into_iter().flat_map(|f| ["--folder".to_owned(), f]);
        folder.chain(text(&self.game)).collect()
    }
}

enum Loaded {
    Game(Box<dyn Source>),
    Model(Box<LoadedModel>, usize),
    Textures(Vec<Texture>),
    Sound(Sound),
    World(Box<World>, usize),
    /// Finished export, or why it failed
    Saved(Result<Saved, String>),
}

/// What the last export wrote, until the user closes the note
struct Saved {
    text: String,
    dir: PathBuf,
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
    /// Error shown for a while
    toast: Option<(String, Instant)>,
    saved: Option<Saved>,
    folders: Option<Folders>,
    /// The question about the place, while it is open
    setup: Option<Setup>,
    focused: bool,
    batch: Option<Batch>,
    download: Download,
    keyarts: Keyarts,
    update: Update,
    args: Args,
    frames_idle: u32,
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>, args: Args) -> Self {
        theme::apply(&cc.egui_ctx);
        let state = cc.wgpu_render_state.as_ref().expect("the wgpu renderer is always enabled");
        let (tx, rx) = channel();
        let mut app = Self {
            games: Vec::new(),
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
            saved: None,
            folders: None,
            setup: None,
            focused: true,
            batch: None,
            // Gets its place together with the folders
            download: Download::new(PathBuf::new()),
            keyarts: Keyarts::new(),
            update: Update::search(&cc.egui_ctx),
            args,
            frames_idle: 0,
        };
        let stored = match &app.args.folder {
            Some(place) => {
                let f = Folders::at(place);
                if let Err(e) = f.create() {
                    app.fail(format!("{e:#}"));
                }
                Stored::Found(f)
            }
            None => Folders::load(&folders::settings()),
        };
        match stored {
            Stored::Found(f) => app.use_folders(f),
            Stored::Missing(old) => app.setup = Some(Setup::first(Some(old))),
            Stored::Nothing => app.setup = Some(Setup::first(None)),
        }
        app.find_games();
        if let Some(p) = app.args.game.clone() {
            app.open(&cc.egui_ctx, p);
        }
        if app.args.download {
            app.download.ask();
        }
        app
    }

    fn fail(&mut self, text: String) {
        self.toast = Some((text, Instant::now()));
    }

    fn use_folders(&mut self, f: Folders) {
        // Deleted subfolders come back; a write-protected place still works for viewing.
        if let Err(e) = f.create() {
            self.fail(format!("{e:#}"));
        }
        self.download = Download::new(f.mobile().join(pack::NAME));
        self.folders = Some(f);
        self.find_games();
    }

    /// Updates the list of games. Those opened from elsewhere stay in it.
    fn find_games(&mut self) {
        let mut found = self.folders.as_ref().map(|f| library::discover(&f.games())).unwrap_or_default();
        found.extend(std::mem::take(&mut self.games).into_iter().filter(|p| p.exists()));
        for g in found {
            if !self.games.contains(&g) {
                self.games.push(g);
            }
        }
    }

    /// Folder for exports from the open game
    fn export_folder(&mut self) -> Option<PathBuf> {
        let g = self.game.as_ref()?;
        let Some(f) = &self.folders else {
            self.setup = Some(Setup::first(None));
            return None;
        };
        let dir = f.export(&display_name(&g.path));
        if let Some(text) = g.source.credits() {
            let write = || std::fs::create_dir_all(&dir).and_then(|()| std::fs::write(dir.join("CREDITS.txt"), text));
            if let Err(e) = write() {
                self.fail(format!("{} lässt sich nicht beschreiben: {e}", dir.display()));
                return None;
            }
        }
        Some(dir)
    }

    /// Puts a small file into the folder for exports.
    fn save(&mut self, file: Output) {
        let Some(dir) = self.export_folder() else { return };
        match file.data.and_then(|d| folders::save(&dir, &file.name, file.extension, &d)) {
            Ok(path) => self.saved = Some(Saved { text: format!("Gespeichert: {}", file_label(&path)), dir }),
            Err(e) => self.fail(format!("{e:#}")),
        }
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
        let Some(dir) = self.export_folder() else { return };
        let (label, name) = (format!("{name} wird exportiert …"), name.to_owned());
        let work = move || -> anyhow::Result<Saved> {
            let out = export::glb(&model, &batch::file_name(&name), scale)?;
            let path = folders::save(&dir, &name, "glb", &out.glb)?;
            let mut text = format!(
                "Exportiert: {} ({} Animationen, {:.1} MB)",
                file_label(&path),
                out.animations,
                out.glb.len() as f32 / 1e6
            );
            for n in &out.notes {
                text += &format!("\nHinweis: {n}");
            }
            Ok(Saved { text, dir })
        };
        self.spawn(ctx, label, 0, move || Ok(Loaded::Saved(work().map_err(|e| format!("{e:#}")))));
    }

    fn export_many(&mut self, ctx: &egui::Context, list: Vec<usize>, variant: usize) {
        let Some(source) = self.game.as_ref().map(|g| g.source.clone()) else { return };
        if self.batch.as_ref().is_some_and(|b| b.result.is_none()) {
            self.fail("Es läuft bereits ein Export.".into());
            return;
        }
        let Some(kind) = list.first().map(|&i| source.assets()[i].kind) else { return };
        let Some(folder) = self.export_folder() else { return };
        let progress = Arc::new(Progress::default());
        let (tx, rx) = channel();
        self.batch = Some(Batch { kind, total: list.len(), progress: progress.clone(), rx, result: None });
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let result = std::fs::create_dir_all(&folder)
                .map_err(|e| anyhow::anyhow!("{} lässt sich nicht anlegen: {e}", folder.display()))
                .and_then(|()| batch::export(&*source, &list, variant, &folder, &progress));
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
            if r.job == self.job {
                self.busy = None;
            }
            // Exports are reported even if something else was opened meanwhile.
            if let Ok(Loaded::Saved(result)) = r.result {
                match result {
                    Ok(s) => self.saved = Some(s),
                    Err(e) => self.fail(e),
                }
                continue;
            }
            if r.job != self.job {
                continue;
            }
            let loaded = match r.result {
                Ok(l) => l,
                Err(e) => {
                    self.fail(e);
                    continue;
                }
            };
            if let Loaded::Game(source) = loaded {
                let browser = Browser::new(source.assets());
                let path = self.args.game.clone().unwrap_or_default();
                self.game = Some(Game { path, source: source.into(), browser });
                self.apply_selection(ctx);
                if let Some(group) = self.args.export.take() {
                    let Some(g) = &mut self.game else { continue };
                    let of = |kind| -> Vec<usize> {
                        let assets = g.source.assets().iter().enumerate();
                        assets.filter(|(_, a)| a.kind == kind && a.group == group).map(|(i, _)| i).collect()
                    };
                    let kinds = [Kind::Model, Kind::Texture, Kind::World];
                    let list = kinds.into_iter().map(of).find(|l| !l.is_empty()).unwrap_or_default();
                    g.browser.marked.extend(&list);
                    self.export_many(ctx, list, 0);
                }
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
                Loaded::Game(_) | Loaded::Saved(_) => {}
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
                if let Some(f) = &self.folders {
                    if ui.selectable_label(false, "Ordner PkmViewer öffnen").on_hover_text(f.root.display().to_string()).clicked() {
                        open_folder(&f.root);
                    }
                    if ui.add_enabled(!self.download.is_running(), egui::Button::selectable(false, "Speicherort ändern …")).clicked() {
                        self.setup = Some(Setup::change(f.clone()));
                    }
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
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| self.update.button(ui));
        });
    }

    fn welcome(&mut self, ui: &mut Ui) {
        // Updates of a complete pack are in the menu at the top.
        let state = self.download.state();
        let offer = state != State::Complete && !self.download.is_running();
        let count = self.games.len() + offer as usize;
        // Heading and buttons need about 130 points.
        let height = 130.0 + count as f32 * (keyart::ENTRY.y + ui.spacing().item_spacing.y);
        let top = ((ui.available_height() - height) * 0.4).max(24.0);
        let mut chosen = None;
        egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| ui.vertical_centered(|ui| {
            ui.add_space(top);
            ui.label(egui::RichText::new("Modelle, Texturen, Animationen und Sounds ansehen").size(22.0).strong());
            ui.label(theme::muted("NDS-ROM (.nds), entschlüsselte 3DS-ROM (.cia, .3ds) oder entpackten Switch-Ordner öffnen, auch per Drag & Drop"));
            ui.add_space(20.0);
            let store = self.folders.as_ref().map(Folders::keyarts);
            for p in &self.games {
                if self.keyarts.entry(ui, p, store.clone(), &display_name(p), library::platform_of(p)) {
                    chosen = Some(p.clone());
                }
            }
            if offer {
                let detail = if state == State::Missing { pack::SIZE } else { "Ein Teil der Modelle fehlt noch" };
                if self.keyarts.entry(ui, &self.download.dir, store, self.download.label(), detail) {
                    self.download.ask();
                }
            }
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                ui.add_space((ui.available_width() - 390.0).max(0.0) / 2.0);
                chosen = chosen.take().or(open_buttons(ui));
                if let Some(f) = &self.folders
                    && ui.button("Games-Ordner öffnen").on_hover_text("Neue ROMs hier ablegen").clicked()
                {
                    open_folder(&f.games());
                }
            });
            ui.add_space(24.0);
        }));
        if let Some(p) = chosen {
            self.open(ui.ctx(), p);
        }
    }

    /// Tells about an export and leads to its folder.
    fn saved_bar(&mut self, ui: &mut Ui) {
        let Some(s) = &self.saved else { return };
        let mut close = false;
        let line = egui::Stroke::new(1.0, theme::LINE);
        let frame = theme::panel(theme::PANEL, 0).inner_margin(egui::Margin::symmetric(16, 10)).stroke(line);
        egui::Panel::bottom("saved").show_separator_line(false).frame(frame).show(ui, |ui| {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                close = ui.button("Schließen").clicked();
                if ui.button("Ordner öffnen").on_hover_text(s.dir.display().to_string()).clicked() {
                    open_folder(&s.dir);
                    close = true;
                }
                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| ui.add(egui::Label::new(&s.text).wrap()));
            });
        });
        if close {
            self.saved = None;
        }
    }

    fn show_setup(&mut self, ctx: &egui::Context) {
        let Some(answer) = self.setup.as_mut().and_then(|s| s.show(ctx)) else { return };
        self.setup = None;
        if let Answer::Use(f) = answer {
            if let Err(e) = f.remember(&folders::settings()) {
                self.fail(format!("{e:#}"));
            }
            // From now on, also after an update, the settings count.
            self.args.folder = None;
            // The games at the old place belong to the old folder.
            self.games = self.game.iter().map(|g| g.path.clone()).collect();
            self.use_folders(f);
        }
    }

    fn show_toast(&mut self, ui: &Ui) {
        let Some((text, since)) = &self.toast else { return };
        if since.elapsed().as_secs() >= 10 {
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
                    ui.colored_label(theme::ERROR, text);
                });
            });
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(500));
    }

    /// Saves the window to a file once everything has loaded, then exits.
    fn screenshot(&mut self, ctx: &egui::Context) {
        let Some(path) = self.args.screenshot.clone() else { return };
        ctx.request_repaint();
        if self.busy.is_none() && !self.keyarts.is_loading() && self.batch.as_ref().is_none_or(|b| b.result.is_some()) {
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

        // ROMs are usually added in another window.
        let focused = ctx.input(|i| i.focused);
        if focused && !self.focused {
            self.find_games();
        }
        self.focused = focused;

        self.batch_bar(ui);
        self.saved_bar(ui);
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
        let exporting = self.batch.as_ref().is_some_and(|b| b.result.is_none());
        if self.update.bar(ui, exporting || self.download.is_running() || self.busy.is_some()) {
            self.update.restart(&ctx, &self.args.again());
        }
        self.update.window(ui);
        self.show_setup(&ctx);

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
            self.export_many(&ctx, models, 0);
        }

        let mut action = None;
        let mut world_action = None;
        let mut output = None;
        if matches!(self.view, View::Model | View::Texture | View::World) {
            let side = egui::Panel::right("details").default_size(330.0).size_range(260.0..=560.0);
            side.frame(theme::panel(theme::PANEL, 12)).show(ui, |ui| match self.view {
                View::Model => action = self.models.show_side(ui),
                View::World => world_action = self.worlds.show_side(ui),
                _ => output = self.textures.show_side(ui),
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
            View::Sound => output = self.sounds.show(ui),
        });
        let action = match world_action {
            Some(world_view::Action::Variant(v)) => Some(Action::Variant(v)),
            Some(world_view::Action::Save(o)) => Some(Action::Save(o)),
            Some(world_view::Action::Export(v)) => {
                if let Some(i) = self.game.as_ref().and_then(|g| g.browser.selected) {
                    self.export_many(&ctx, vec![i], v);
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
                    let model = self.game.as_ref().and_then(|g| Some(&g.source.assets()[g.browser.selected?].name));
                    let name = model.map_or_else(|| t.name.clone(), |m| format!("{m} – {}", t.name));
                    self.textures.set(&ctx, name, vec![t], pixels);
                    self.view = View::Texture;
                }
            }
            Some(Action::Export(model, name)) => self.export(&ctx, model, &name),
            Some(Action::Save(o)) => output = Some(o),
            None => {}
        }
        if let Some(o) = output {
            self.save(o);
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

fn file_label(path: &Path) -> String {
    path.file_name().unwrap_or_default().to_string_lossy().into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_update_returns_to_the_open_game() {
        let parse = |list: &[&str]| Args::parse(list.iter().map(|s| s.to_string()));
        let a = parse(&["--download", "--folder", "D:/My games", "--export", "x", "D:/a b.nds"]);
        let again = Args::parse(a.again().into_iter());
        assert_eq!(again, parse(&["D:/a b.nds", "--folder", "D:/My games"]));
        assert!(Args::default().again().is_empty());
    }

    #[test]
    fn game_names_are_tidy() {
        assert_eq!(tidy("000400000011C400 Omega Ruby (CTR-P-ECRA) (W) (v3.3.0).standard"), "Omega Ruby (W) (v3.3.0)");
        assert_eq!(tidy("Pokemon_Black"), "Pokemon Black");
    }
}
