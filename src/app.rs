//! Application state, background loading and window layout.

use crate::ui::{Output, Place, amount};
use crate::ui::agents::Agents;
use crate::ui::licenses::Licenses;
use crate::ui::browser::Browser;
use crate::ui::data_view::{self, DataView};
use crate::ui::download::Download;
use crate::ui::home::{self, Home};
use crate::ui::keyart::Keyarts;
use crate::ui::model_view::{Action, ModelView};
use crate::ui::setup::{Answer, Setup};
use crate::ui::sound_view::SoundView;
use crate::ui::steps::{Steps, save_window};
use crate::ui::texture_view::TextureView;
use crate::ui::theme;
use crate::ui::update::Update;
use crate::ui::world_marks::Known;
use crate::ui::world_view::{self, WorldView};
use eframe::egui::containers::menu::{MenuButton, MenuConfig};
use eframe::egui::{self, Ui};
use pkm_rom_viewer::audio::Sound;
use pkm_rom_viewer::batch::{self, Progress, Summary};
use pkm_rom_viewer::naming::{self, Places};
use pkm_rom_viewer::{crash, english};
use pkm_rom_viewer::folders::{self, Folders, Stored};
use pkm_rom_viewer::gamedata::{self, Dataset};
use pkm_rom_viewer::games::{self, Info};
use pkm_rom_viewer::library::{self, Kind, LoadedModel, Source};
use pkm_rom_viewer::icon::pokeball;
use pkm_rom_viewer::masters::{pack, source::is_pack};
use pkm_rom_viewer::scene::Texture;
use pkm_rom_viewer::world::World;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::Ordering::Relaxed;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Instant;

/// `pkm-rom-viewer --mcp [--folder <folder>]` or
/// `pkm-rom-viewer [game] [--select <name>] [--data <table or record>] [--clip <name>] [--place <name>] [--export <group>] [--download] [--agents] [--licenses] [--folder <folder>] [--screenshot <png>] [--steps <input>]`
#[derive(Default)]
#[cfg_attr(test, derive(Debug, PartialEq))]
pub struct Args {
    game: Option<PathBuf>,
    select: Option<String>,
    /// Table or record to show in the tab for data
    data: Option<String>,
    clip: Option<String>,
    place: Option<String>,
    export: Option<String>,
    /// Shows the question about the model pack
    download: bool,
    /// Shows how to connect AI agents
    agents: bool,
    /// Shows the licenses
    licenses: bool,
    /// Used for this start instead of the chosen place
    pub folder: Option<PathBuf>,
    /// Serves AI agents instead of opening a window
    pub mcp: bool,
    screenshot: Option<PathBuf>,
    /// Input to try the window out with, see [`Steps`]
    steps: Option<String>,
}

impl Args {
    pub fn parse(mut it: impl Iterator<Item = String>) -> Self {
        let mut a = Self::default();
        while let Some(s) = it.next() {
            match s.as_str() {
                "--select" => a.select = it.next(),
                "--data" => a.data = it.next(),
                "--clip" => a.clip = it.next(),
                "--place" => a.place = it.next(),
                "--export" => a.export = it.next(),
                "--download" => a.download = true,
                "--agents" => a.agents = true,
                "--licenses" => a.licenses = true,
                "--mcp" => a.mcp = true,
                "--folder" => a.folder = it.next().map(Into::into),
                "--screenshot" => a.screenshot = it.next().map(Into::into),
                "--steps" => a.steps = it.next(),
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
    Data(Arc<Dataset>),
    /// Finished export of data
    Saved(Saved),
}

/// What the last export wrote, until the user closes the note
struct Saved {
    text: String,
    dir: PathBuf,
}

impl Saved {
    /// Leads to the folder of the file
    fn file(text: String, path: &Path) -> Self {
        Self { text, dir: path.parent().unwrap_or(path).to_owned() }
    }
}

/// Number of all exports of data. What is loaded meanwhile has numbers of its own.
const SAVING: u64 = 0;

struct Reply {
    job: u64,
    asset: usize,
    result: Result<Loaded, String>,
}

struct Game {
    path: PathBuf,
    info: Info,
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

const TEXT_SIZES: [(f32, &str); 4] = [(0.9, "Klein"), (1.0, "Normal"), (1.15, "Groß"), (1.3, "Sehr groß")];

#[derive(Clone, Copy, PartialEq)]
enum View {
    Empty,
    Model,
    Texture,
    Sound,
    World,
    Data,
}

pub struct App {
    games: Vec<Info>,
    /// Games found in the background
    found: (Sender<Vec<Info>>, Receiver<Vec<Info>>),
    searching: bool,
    game: Option<Game>,
    home: Home,
    /// The start page is shown, also while a game stays open.
    at_home: bool,
    logo: egui::TextureHandle,
    view: View,
    models: ModelView,
    textures: TextureView,
    sounds: SoundView,
    worlds: WorldView,
    data: DataView,
    tx: Sender<Reply>,
    rx: Receiver<Reply>,
    /// Number of the latest request; older replies are ignored.
    job: u64,
    busy: Option<(String, Instant)>,
    /// The export of data that is running
    saving: Option<(String, Instant)>,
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
    agents: Agents,
    licenses: Licenses,
    args: Args,
    frames_idle: u32,
    steps: Option<Steps>,
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>, args: Args) -> Self {
        theme::apply(&cc.egui_ctx);
        if let Some(z) = folders::read(&folders::settings(), "text").as_f64() {
            cc.egui_ctx.set_zoom_factor((z as f32).clamp(0.5, 3.0));
        }
        let state = cc.wgpu_render_state.as_ref().expect("the wgpu renderer is always enabled");
        let (tx, rx) = channel();
        let logo = egui::ColorImage::from_rgba_unmultiplied([96, 96], &pokeball(96));
        let mut app = Self {
            games: Vec::new(),
            found: channel(),
            searching: false,
            game: None,
            home: Home::default(),
            at_home: true,
            logo: cc.egui_ctx.load_texture("logo", logo, egui::TextureOptions::LINEAR),
            view: View::Empty,
            models: ModelView::new(state),
            textures: TextureView::default(),
            sounds: SoundView::new(),
            worlds: WorldView::new(),
            data: DataView::default(),
            tx,
            rx,
            job: 0,
            busy: None,
            saving: None,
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
            agents: Agents::default(),
            licenses: Licenses::default(),
            args,
            frames_idle: 0,
            steps: None,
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
            Stored::Found(f) => app.use_folders(&cc.egui_ctx, f),
            Stored::Missing(old) => app.setup = Some(Setup::first(Some(old))),
            Stored::Nothing => app.setup = Some(Setup::first(None)),
        }
        if let Some(p) = app.args.game.clone() {
            app.open(&cc.egui_ctx, p);
        }
        if app.args.download {
            app.download.ask();
        }
        if app.args.agents {
            app.agents.ask();
        }
        if app.args.licenses {
            app.licenses.ask();
        }
        match app.args.steps.as_deref().map(Steps::parse) {
            Some(Ok(s)) => app.steps = Some(s),
            Some(Err(e)) => app.fail(format!("Unbekannter Schritt: {e}")),
            None => {}
        }
        app
    }

    fn fail(&mut self, text: String) {
        self.toast = Some((text, Instant::now()));
    }

    fn use_folders(&mut self, ctx: &egui::Context, f: Folders) {
        // Deleted subfolders come back; a write-protected place still works for viewing.
        if let Err(e) = f.create() {
            self.fail(format!("{e:#}"));
        }
        self.download = Download::new(f.mobile().join(pack::NAME));
        self.keyarts.store = Some(f.keyarts());
        self.folders = Some(f);
        self.find_games(ctx);
    }

    /// Updates the list of games in the background, since a drive may have to
    /// wake up first. Those opened from elsewhere stay in the list.
    fn find_games(&mut self, ctx: &egui::Context) {
        let Some(dir) = self.folders.as_ref().map(Folders::games).filter(|_| !self.searching) else { return };
        self.searching = true;
        let known: Vec<PathBuf> = self.games.iter().map(|g| g.path.clone()).collect();
        let (tx, ctx) = (self.found.0.clone(), ctx.clone());
        std::thread::spawn(move || {
            let mut list = library::discover(&dir);
            list.extend(known.into_iter().filter(|p| p.exists()));
            let mut infos: Vec<Info> = Vec::new();
            for p in list {
                if !infos.iter().any(|i| i.path == p) {
                    infos.push(games::identify(&p));
                }
            }
            let _ = tx.send(infos);
            ctx.request_repaint();
        });
    }

    /// Adds a game to the list and returns what is known about it.
    fn add_game(&mut self, path: &Path) -> Info {
        if let Some(i) = self.games.iter().find(|i| i.path == path) {
            return i.clone();
        }
        let info = games::identify(path);
        self.games.push(info.clone());
        self.sort_games();
        info
    }

    /// In the order they came out, on each console
    fn sort_games(&mut self) {
        self.games.sort_by_key(|g| (g.system, g.year.unwrap_or(u16::MAX), g.title.clone(), g.path.clone()));
    }

    /// Folder for exports from the open game
    fn export_folder(&mut self) -> Option<PathBuf> {
        let g = self.game.as_ref()?;
        let Some(f) = &self.folders else {
            self.setup = Some(Setup::first(None));
            return None;
        };
        let dir = f.export(&g.info.title);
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
        let Some(source) = self.game.as_ref().map(|g| g.source.clone()) else { return };
        let assets = source.assets();
        let places = |i: usize| Places::new(assets, assets[i].kind);
        let (place, new) = match file.place {
            Place::Asset(i) => (places(i).of(i).to_owned(), false),
            Place::Picture(i, names, n) => (places(i).pictures(i, &names).swap_remove(n), false),
            Place::File(path) => (path, false),
            Place::Snapshot(name) => (format!("{}/{}", naming::SNAPSHOTS, naming::technical(&english::name(&name, ""))), true),
        };
        let extension = file.extension;
        let write = |d: Vec<u8>| if new { folders::save_new(&dir, &place, extension, &d) } else { folders::save(&dir, &format!("{place}.{extension}"), &d) };
        match file.data.and_then(write) {
            Ok(path) => self.saved = Some(Saved::file(format!("Gespeichert: {}", file_label(&path)), &path)),
            Err(e) => self.fail(format!("{e:#}")),
        }
    }

    /// Loads something in the background. Whatever was still loading is ignored.
    fn spawn(
        &mut self, ctx: &egui::Context, label: String, asset: usize,
        work: impl FnOnce() -> anyhow::Result<Loaded> + Send + 'static,
    ) {
        self.job += 1;
        self.busy = Some((label, Instant::now()));
        self.run(ctx, self.job, asset, work);
    }

    /// Runs `work` on a background thread. Damaged files must never take
    /// down the viewer, so panics are reported like errors.
    fn run(&self, ctx: &egui::Context, job: u64, asset: usize, work: impl FnOnce() -> anyhow::Result<Loaded> + Send + 'static) {
        let (tx, ctx) = (self.tx.clone(), ctx.clone());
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
        self.at_home = false;
        self.sounds.clear();
        self.models.clear();
        self.worlds.clear();
        self.data.clear();
        self.view = View::Empty;
        self.game = None;
        self.add_game(&path);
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

    /// Reads the data of the game when they are looked at for the first time.
    fn load_data(&mut self, ctx: &egui::Context) {
        let Some(source) = self.game.as_ref().map(|g| g.source.clone()).filter(|_| !self.data.is_loaded() && self.busy.is_none()) else { return };
        self.spawn(ctx, "Daten werden gelesen …".into(), 0, move || {
            let data = source.data().ok_or_else(|| anyhow::anyhow!("Die Daten dieses Spiels lassen sich nicht lesen."))?;
            // Prepares the search as well.
            data.find("pokemon", "x");
            Ok(Loaded::Data(data))
        });
    }

    fn data_action(&mut self, ctx: &egui::Context, action: data_view::Action) {
        let Some(g) = &mut self.game else { return };
        match action {
            data_view::Action::Open(path) => {
                let assets = g.source.assets();
                if let Some(i) = assets.iter().position(|a| a.path == path) {
                    g.browser.select(assets, i);
                    self.load(ctx, i, 0);
                }
            }
            data_view::Action::Export(table) => {
                let source = g.source.clone();
                if self.saving.is_some() {
                    self.fail("Es läuft bereits ein Export.".into());
                    return;
                }
                let Some(dir) = self.export_folder().map(|d| d.join(naming::DATA)) else { return };
                self.saving = Some(("Daten werden exportiert …".into(), Instant::now()));
                self.run(ctx, SAVING, 0, move || {
                    let data = source.data().ok_or_else(|| anyhow::anyhow!("Die Daten dieses Spiels lassen sich nicht lesen."))?;
                    let only = table.map(|t| vec![t.to_owned()]);
                    let files = gamedata::export::export(&data, &source.title(), source.assets(), only.as_deref(), &dir)?;
                    Ok(Loaded::Saved(Saved { text: format!("Exportiert: {} JSON-Dateien", thousands(files.len())), dir }))
                });
            }
        }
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
                        Kind::Sound => "Sounds werden exportiert",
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
        while let Ok(list) = self.found.1.try_recv() {
            self.searching = false;
            // Something may have been opened in the meantime.
            let missing = std::mem::replace(&mut self.games, list);
            let missing: Vec<Info> = missing.into_iter().filter(|g| g.path.exists() && !self.games.iter().any(|i| i.path == g.path)).collect();
            self.games.extend(missing);
            self.sort_games();
        }
        while let Ok(r) = self.rx.try_recv() {
            // Exports are reported even if something else was opened meanwhile.
            if r.job == SAVING {
                self.saving = None;
                match r.result {
                    Ok(Loaded::Saved(s)) => self.saved = Some(s),
                    Ok(_) => {}
                    Err(e) => self.fail(e),
                }
                continue;
            }
            if r.job != self.job {
                continue;
            }
            self.busy = None;
            let loaded = match r.result {
                Ok(l) => l,
                Err(e) => {
                    self.fail(e);
                    // Otherwise they would be read again and again.
                    if !self.data.is_loaded() {
                        self.worlds.no_data();
                    }
                    if let Some(g) = self.game.as_mut().filter(|g| g.browser.data && !self.data.is_loaded()) {
                        (g.browser.data, g.browser.has_data) = (false, false);
                    }
                    continue;
                }
            };
            if let Loaded::Game(source) = loaded {
                let mut browser = Browser::new(source.assets());
                browser.has_data = source.has_data();
                browser.data = browser.has_data && self.args.data.is_some();
                let path = self.args.game.clone().unwrap_or_default();
                let info = self.add_game(&path);
                self.game = Some(Game { path, info, source: source.into(), browser });
                self.apply_selection(ctx);
                if let Some(group) = self.args.export.take() {
                    let Some(g) = &mut self.game else { continue };
                    let of = |kind| -> Vec<usize> {
                        let assets = g.source.assets().iter().enumerate();
                        assets.filter(|(_, a)| a.kind == kind && a.group == group).map(|(i, _)| i).collect()
                    };
                    let kinds = [Kind::Model, Kind::Texture, Kind::Sound, Kind::World];
                    let list = kinds.into_iter().map(of).find(|l| !l.is_empty()).unwrap_or_default();
                    g.browser.marked.extend(&list);
                    self.export_many(ctx, list, 0);
                }
                continue;
            }
            let Some(g) = &self.game else { continue };
            let Some(a) = g.source.assets().get(r.asset) else { continue };
            match loaded {
                Loaded::Model(m, variant) => {
                    self.models.set(r.asset, *m, a.name.clone(), a.path.clone(), variant);
                    if let Some(c) = self.args.clip.take() {
                        self.models.play_clip(&c);
                    }
                    self.view = View::Model;
                }
                Loaded::Textures(t) => {
                    self.textures.set(ctx, Place::Asset(r.asset), a.name.clone(), t, is_pixel_art(g.source.platform()));
                    self.view = View::Texture;
                }
                Loaded::Sound(s) => {
                    self.sounds.set(r.asset, a.name.clone(), a.group.clone(), s);
                    self.view = View::Sound;
                }
                Loaded::World(w, variant) => {
                    self.worlds.set(r.asset, *w, a.path.clone(), variant);
                    if let Some(p) = self.args.place.take() {
                        self.worlds.visit(&p);
                    }
                    self.view = View::World;
                }
                Loaded::Data(d) => {
                    self.data.set(d, &*g.source);
                    if let Some(what) = self.args.data.take() {
                        self.data.find(&what);
                        if let Some(p) = self.args.place.take() {
                            self.data.focus(&p);
                        }
                    }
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
            let size = egui::vec2(162.0, 34.0);
            let (rect, resp) = ui.allocate_exact_size(size, egui::Sense::click());
            resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Startseite"));
            let ball = egui::Rect::from_center_size(egui::pos2(rect.left() + 15.0, rect.center().y), egui::vec2(28.0, 28.0));
            egui::Image::new(&self.logo).paint_at(ui, ball);
            let color = if resp.hovered() { theme::ACCENT } else { egui::Color32::WHITE };
            ui.painter().text(egui::pos2(ball.right() + 9.0, rect.center().y), egui::Align2::LEFT_CENTER, "Pkm ROM Viewer", theme::bold(15.5), color);
            if resp.on_hover_text("Alle Spiele").on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                self.at_home = true;
                self.sounds.stop();
                self.find_games(ui.ctx());
            }
            let mut chosen = None;
            let current = self.args.game.as_ref().filter(|_| self.game.is_some() || self.busy.is_some());
            if let Some(info) = current.and_then(|p| self.games.iter().find(|i| i.path == *p)) {
                ui.separator();
                // Room for the arrow, which the font does not have
                let text = egui::RichText::new(format!("{}      ", info.title)).size(14.0).color(egui::Color32::WHITE);
                let menu = ui.menu_button(text, |ui| {
                    ui.set_min_width(280.0);
                    egui::ScrollArea::vertical().max_height(560.0).show(ui, |ui| {
                        let mut system = None;
                        for g in self.games.iter().filter(|g| g.state == games::State::Ready) {
                            if system.replace(g.system) != Some(g.system) {
                                ui.add_space(4.0);
                                ui.label(theme::heading(g.system.label()));
                            }
                            let on = !self.at_home && g.path == info.path;
                            if theme::row(ui, on, &g.title, "", 0.0).clicked() {
                                chosen = Some(g.path.clone());
                                ui.close();
                            }
                        }
                    });
                });
                let c = menu.response.rect.right_center() - egui::vec2(15.0, -1.0);
                let arrow = [(-4.5, -2.5), (4.5, -2.5), (0.0, 2.5)].map(|(x, y)| c + egui::vec2(x, y)).to_vec();
                ui.painter().add(egui::Shape::convex_polygon(arrow, theme::MUTED, egui::Stroke::NONE));
                ui.label(theme::muted(info.system.label()));
            }
            if let Some(p) = chosen {
                self.enter(ui.ctx(), p);
            }
            if let Some((label, since)) = self.busy.as_ref().or(self.saving.as_ref()) {
                // Avoid flicker for quick loads.
                if since.elapsed().as_millis() > 150 {
                    ui.add_space(10.0);
                    ui.spinner();
                    ui.label(theme::muted(label));
                }
                ui.ctx().request_repaint();
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                self.menu(ui);
                self.update.button(ui);
            });
        });
    }

    /// Everything that is not about a single game
    fn menu(&mut self, ui: &mut Ui) {
        let config = MenuConfig::new().close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside);
        MenuButton::new("Einstellungen").config(config).ui(ui, |ui| {
            ui.set_width(330.0);
            if let Some(f) = &self.folders {
                if ui.button("Ordner PkmViewer öffnen").on_hover_text(f.root.display().to_string()).clicked() {
                    open_folder(&f.root);
                    ui.close();
                }
                if ui.add_enabled(!self.download.is_running(), egui::Button::new("Speicherort ändern …")).clicked() {
                    self.setup = Some(Setup::change(f.clone()));
                    ui.close();
                }
                ui.separator();
            }
            ui.label(theme::heading("SCHRIFTGRÖSSE"));
            let mut size = ui.ctx().zoom_factor();
            // Everything grows with the letters, or they would not fit any more.
            if theme::segmented(ui, &mut size, &TEXT_SIZES.map(|(z, l)| (z, l.to_owned()))) {
                ui.ctx().set_zoom_factor(size);
                if let Err(e) = folders::write(&folders::settings(), "text", ((size as f64 * 100.0).round() / 100.0).into()) {
                    self.fail(format!("{e:#}"));
                }
            }
            ui.separator();
            if ui.add_enabled(!self.download.is_running(), egui::Button::new(self.download.label())).clicked() {
                self.download.ask();
                ui.close();
            }
            if ui.button("KI-Agenten verbinden (MCP) …").clicked() {
                self.agents.ask();
                ui.close();
            }
            ui.separator();
            if ui.button("Lizenzen …").clicked() {
                self.licenses.ask();
                ui.close();
            }
            let failures = crash::file(&folders::settings());
            if failures.is_file() && ui.button("Fehlerprotokoll öffnen").on_hover_text("Hilft bei einer Fehlermeldung auf GitHub. Die Datei bleibt auf diesem Computer.").clicked() {
                open_folder(&failures);
                ui.close();
            }
            ui.label(theme::muted(format!("Version {}", env!("CARGO_PKG_VERSION"))));
        });
    }

    /// Opens a game, or returns to it if it is still open.
    fn enter(&mut self, ctx: &egui::Context, path: PathBuf) {
        if self.game.as_ref().is_some_and(|g| g.path == path) {
            self.at_home = false;
        } else {
            self.open(ctx, path);
        }
    }

    fn start_page(&mut self, ui: &mut Ui) {
        let pack = (self.download.state(), self.download.dir.as_path());
        match self.home.show(ui, &self.games, &mut self.keyarts, self.searching, pack) {
            Some(home::Action::Open(p)) => self.enter(ui.ctx(), p),
            Some(home::Action::Choose { folder }) => {
                if let Some(p) = choose(folder) {
                    self.open(ui.ctx(), p);
                }
            }
            Some(home::Action::ShowGames) => match &self.folders {
                Some(f) => open_folder(&f.games()),
                None => self.setup = Some(Setup::first(None)),
            },
            Some(home::Action::Download) => self.download.ask(),
            None => {}
        }
    }

    /// What an opened game has to offer, until something is chosen from it
    fn overview(&mut self, ui: &mut Ui) {
        let Some(g) = &mut self.game else { return };
        let assets = g.source.assets();
        let rect = ui.available_rect_before_wrap();
        let kinds = [(Kind::Model, "Modelle"), (Kind::Texture, "Texturen"), (Kind::Sound, "Sounds"), (Kind::World, "Karten")];
        let counts: Vec<_> = kinds.iter().map(|(k, l)| (*k, *l, assets.iter().filter(|a| a.kind == *k).count())).filter(|c| c.2 > 0).collect();
        let tile = egui::vec2(128.0, 76.0);
        let tiles = counts.len() + usize::from(g.browser.has_data);
        let width = (tiles as f32 * (tile.x + 12.0) - 12.0).max(420.0);
        let area = egui::Rect::from_center_size(rect.center(), egui::vec2(width.min(rect.width() - 24.0), 300.0));
        ui.scope_builder(egui::UiBuilder::new().max_rect(area), |ui| {
            ui.horizontal(|ui| {
                let (art, _) = ui.allocate_exact_size(egui::vec2(112.0, 112.0), egui::Sense::hover());
                self.keyarts.paint(ui, &g.path, &g.info.title, art, egui::CornerRadius::same(10), false);
                ui.add_space(8.0);
                ui.vertical(|ui| {
                    ui.add_space(16.0);
                    ui.label(egui::RichText::new(&g.info.title).font(theme::bold(24.0)).color(egui::Color32::WHITE));
                    let year = g.info.year.map(|y| format!("  ·  {y}")).unwrap_or_default();
                    ui.label(theme::muted(format!("{}{year}", g.info.system.label())).size(13.0));
                    ui.label(theme::muted("Wähle links etwas zum Ansehen aus.").size(13.0));
                });
            });
            ui.add_space(18.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 12.0;
                let data = g.browser.has_data.then(|| (None, "Tabellen, Skripte", "Daten".to_owned()));
                for (kind, label, n) in counts.into_iter().map(|(k, l, n)| (Some(k), l, thousands(n))).chain(data) {
                    let (r, resp) = ui.allocate_exact_size(tile, egui::Sense::click());
                    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, format!("{n} {label}")));
                    let on = kind == (!g.browser.data).then_some(g.browser.kind);
                    let line = egui::Stroke::new(1.0, if on || resp.hovered() { theme::ACCENT } else { theme::LINE });
                    let fill = if resp.hovered() { theme::CARD } else { theme::PANEL };
                    ui.painter().rect(r, egui::CornerRadius::same(10), fill, line, egui::StrokeKind::Inside);
                    let at = |y: f32| egui::pos2(r.left() + 14.0, r.top() + y);
                    ui.painter().text(at(28.0), egui::Align2::LEFT_CENTER, n, theme::bold(21.0), egui::Color32::WHITE);
                    ui.painter().text(at(54.0), egui::Align2::LEFT_CENTER, label, egui::FontId::proportional(13.0), theme::MUTED);
                    if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                        match kind {
                            Some(k) => g.browser.show_kind(k),
                            None => g.browser.data = true,
                        }
                    }
                }
            });
        });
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
            self.games = self.game.iter().map(|g| g.info.clone()).collect();
            self.use_folders(ctx, f);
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

    fn is_loading(&mut self, ctx: &egui::Context) -> bool {
        let exporting = self.batch.as_ref().is_some_and(|b| b.result.is_none());
        self.busy.is_some() || self.saving.is_some() || self.searching || self.keyarts.is_loading() || self.worlds.is_loading() || self.data.is_loading(ctx) || exporting
    }

    /// Saves the window to a file once everything has loaded, then exits.
    fn screenshot(&mut self, ctx: &egui::Context) {
        let Some(path) = self.args.screenshot.clone() else { return };
        ctx.request_repaint();
        if !self.is_loading(ctx) {
            self.frames_idle += 1;
            if self.frames_idle == 60 {
                let close = ctx.clone();
                save_window(ctx, path, move || close.send_viewport_cmd(egui::ViewportCommand::Close));
            }
        }
    }
}

impl eframe::App for App {
    fn raw_input_hook(&mut self, ctx: &egui::Context, input: &mut egui::RawInput) {
        if self.steps.is_some() {
            let busy = self.is_loading(ctx);
            self.steps.as_mut().unwrap().play(ctx, input, busy);
        }
    }

    fn ui(&mut self, ui: &mut Ui, frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.receive(&ctx);
        self.keyarts.receive(&ctx);
        if let Some(p) = ctx.input(|i| i.raw.dropped_files.first().map(|f| f.path().to_path_buf())) {
            self.open(&ctx, p);
        }
        let line = egui::Stroke::new(1.0, theme::LINE);
        let header = theme::panel(theme::PANEL, 0).inner_margin(egui::Margin::symmetric(16, 0)).stroke(line);
        egui::Panel::top("header").exact_size(54.0).show_separator_line(false).frame(header).show(ui, |ui| self.header(ui));

        // ROMs are usually added in another window.
        let focused = ctx.input(|i| i.focused);
        if focused && !self.focused {
            self.find_games(&ctx);
        }
        self.focused = focused;

        self.batch_bar(ui);
        self.saved_bar(ui);
        let running = self.download.is_running();
        let wanted = self.download.bar(ui);
        // Also what an interrupted download left can be viewed.
        let dir = &self.download.dir;
        if running && !self.download.is_running() && is_pack(dir) {
            let dir = dir.clone();
            self.add_game(&dir);
        }
        if let Some(p) = wanted {
            self.open(&ctx, p);
        }
        self.download.window(ui);
        let exporting = self.batch.as_ref().is_some_and(|b| b.result.is_none());
        if self.update.bar(ui, exporting || self.download.is_running() || self.busy.is_some() || self.saving.is_some()) {
            self.update.restart(&ctx, &self.args.again());
        }
        self.update.window(ui);
        self.agents.window(ui);
        self.licenses.window(ui);
        self.show_setup(&ctx);

        if self.at_home {
            egui::CentralPanel::default().frame(theme::panel(theme::BG, 0)).show(ui, |ui| self.start_page(ui));
            self.show_toast(ui);
            self.screenshot(&ctx);
            return;
        }

        let mut picked = None;
        let mut marked = None;
        let mut data_action = None;
        if let Some(g) = &mut self.game {
            egui::Panel::left("browser").default_size(330.0).size_range(260.0..=560.0).frame(theme::panel(theme::PANEL, 12)).show(
                ui,
                |ui| {
                    picked = g.browser.show(ui, g.source.assets());
                    if g.browser.data {
                        data_action = self.data.show_list(ui);
                    }
                },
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
        // Going back to the other tabs shows what was there before.
        let source = self.game.as_ref().filter(|g| g.browser.data).map(|g| g.source.clone());
        let view = if source.is_some() { View::Data } else { self.view };
        if source.is_some() && !self.data.is_loaded() {
            self.load_data(&ctx);
        }
        if view == View::World && self.worlds.wants_data() {
            self.load_data(&ctx);
        }
        if matches!(view, View::Model | View::Texture | View::World) || view == View::Data && self.data.is_loaded() {
            let side = egui::Panel::right("details").default_size(330.0).size_range(260.0..=560.0);
            side.frame(theme::panel(theme::PANEL, 12)).show(ui, |ui| match view {
                View::Data => data_action = data_action.take().or(source.as_ref().and_then(|s| self.data.show_side(ui, s))),
                View::Model => action = self.models.show_side(ui),
                View::World => world_action = self.worlds.show_side(ui),
                _ => output = self.textures.show_side(ui),
            });
        }
        egui::CentralPanel::default().frame(theme::panel(theme::BG, 0)).show(ui, |ui| match view {
            View::Data => data_action = data_action.take().or(source.as_ref().and_then(|s| self.data.show(ui, s))),
            View::Empty if self.game.is_none() && self.busy.is_none() => self.at_home = true,
            View::Empty => self.overview(ui),
            View::Model => {
                if let Some(state) = frame.wgpu_render_state() {
                    action = action.take().or(self.models.show(ui, state));
                }
            }
            View::World => {
                if let Some(state) = frame.wgpu_render_state() {
                    let source = self.game.as_ref().map(|g| g.source.clone());
                    let known = self.data.shared().zip(source.as_ref()).map(|((data, pictures), source)| Known { data, pictures, source });
                    world_action = world_action.take().or(self.worlds.show(ui, state, known));
                }
            }
            View::Texture => self.textures.show(ui),
            View::Sound => output = self.sounds.show(ui),
        });
        if let Some(a) = data_action {
            self.data_action(&ctx, a);
        }
        let action = match world_action {
            Some(world_view::Action::Variant(i, v)) => Some(Action::Variant(i, v)),
            Some(world_view::Action::Save(o)) => Some(Action::Save(o)),
            Some(world_view::Action::Load(i)) => {
                if let Some(g) = &mut self.game {
                    g.browser.select(g.source.assets(), i);
                }
                self.load(&ctx, i, 0);
                None
            }
            Some(world_view::Action::Data(to)) => {
                if let Some(g) = &mut self.game {
                    g.browser.data = true;
                }
                if let Some(a) = self.data.go(to) {
                    self.data_action(&ctx, a);
                }
                None
            }
            Some(world_view::Action::Export(i, v)) => Some(Action::Export(i, v)),
            None => action,
        };
        match action {
            Some(Action::Variant(i, v)) => {
                // Something else may have been chosen that is still loading or damaged.
                if let Some(g) = self.game.as_mut().filter(|g| g.browser.selected != Some(i)) {
                    g.browser.select(g.source.assets(), i);
                }
                self.load(&ctx, i, v);
            }
            Some(Action::OpenTexture(i)) => {
                if let (Some((m, asset, look)), Some(g)) = (self.models.shown(), &self.game)
                    && let Some(t) = m.model.textures.get(i).cloned()
                {
                    let assets = g.source.assets();
                    // Names such as "body" only tell them apart within a model.
                    let names: Vec<&str> = m.model.textures.iter().map(|t| t.name.as_str()).collect();
                    let folder = Places::new(assets, Kind::Model).look(asset, &m.variants, look);
                    let place = Place::File(naming::inside(&folder, &names).swap_remove(i));
                    let name = format!("{} – {}", assets[asset].name, t.name);
                    self.textures.set(&ctx, place, name, vec![t], is_pixel_art(g.source.platform()));
                    self.view = View::Texture;
                }
            }
            Some(Action::Export(i, look)) => self.export_many(&ctx, vec![i], look),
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
        Kind::Sound => ("Sounds", "Dateien"),
        _ => ("Modellen", "Dateien"),
    };
    let files = if s.files > s.written { format!(" als {} {parts}", s.files) } else { String::new() };
    format!("{head}: {} von {total} {what}{files} gespeichert{failed}", s.written)
}

fn open_folder(dir: &Path) {
    let program = if cfg!(windows) { "explorer" } else if cfg!(target_os = "macos") { "open" } else { "xdg-open" };
    // Explorer opens the documents if the path contains `/`, `components` puts `\` there.
    let _ = std::process::Command::new(program).arg(dir.components().collect::<PathBuf>()).spawn();
}

/// Asks for a ROM file, or for the folder of a Switch game.
fn choose(folder: bool) -> Option<PathBuf> {
    if folder {
        return rfd::FileDialog::new().set_title("Entpacktes Switch-Spiel").pick_folder();
    }
    rfd::FileDialog::new().add_filter("Game-Boy-, NDS- und 3DS-ROMs", &["gb", "gbc", "sgb", "gba", "nds", "srl", "cia", "3ds", "cci", "cxi", "app"]).pick_file()
}

/// Consoles whose pictures are made of visible pixels
fn is_pixel_art(platform: &str) -> bool {
    ["Game Boy", "Game Boy Advance", "Nintendo DS"].contains(&platform)
}

/// "12.345"
fn thousands(n: usize) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push('.');
        }
        out.push(c);
    }
    out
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
    fn long_numbers_are_grouped() {
        assert_eq!([7, 1234, 1234567].map(thousands), ["7", "1.234", "1.234.567"]);
    }
}
