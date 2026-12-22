//! 3D preview with animation controls.

use super::theme;
use eframe::egui::{self, Rect, Sense, Ui, vec2};
use eframe::{egui_wgpu, wgpu};
use pkm_rom_viewer::library::LoadedModel;
use pkm_rom_viewer::render::{Camera, Renderer, ViewOptions};
use pkm_rom_viewer::scene::Pose;
use std::collections::BTreeMap;
use std::sync::Arc;

#[derive(Clone, Copy, PartialEq)]
enum Tab {
    Clips,
    Textures,
    Info,
}

pub struct ModelView {
    renderer: Renderer,
    texture: Option<egui::TextureId>,
    options: ViewOptions,
    current: Option<Current>,
    tab: Tab,
    clip_search: String,
    speed: f32,
    looping: bool,
}

struct Current {
    data: Arc<LoadedModel>,
    name: String,
    path: String,
    variant: usize,
    camera: Camera,
    framed: bool,
    /// Active clip per animation kind, so that e.g. joint and texture
    /// animations can run together.
    active: BTreeMap<&'static str, usize>,
    time: f32,
    playing: bool,
    thumbs: Vec<egui::TextureHandle>,
}

pub enum Action {
    Variant(usize),
    OpenTexture(usize),
    Message(String),
    /// Model, suggested file name
    Export(Arc<LoadedModel>, String),
}

impl Current {
    /// Clip shown on the timeline: the longest active one.
    fn main_clip(&self) -> Option<usize> {
        let length = |i: usize| self.data.clips[i].clip.frames() / self.data.clips[i].clip.fps();
        self.active.values().copied().max_by(|&a, &b| length(a).total_cmp(&length(b)))
    }

    fn pose(&self) -> Pose {
        let mut pose = self.data.model.rest_pose();
        for &i in self.active.values() {
            let c = &self.data.clips[i].clip;
            let last = (c.frames() - 1.0).max(0.0);
            // Shorter clips repeat while the main clip runs.
            let f = self.time * c.fps();
            let f = if f > last { f % c.frames().max(1.0) } else { f };
            c.apply(&self.data.model, f.min(last), &mut pose);
        }
        pose
    }

    fn autoplay(&mut self) {
        let clips = &self.data.clips;
        let wanted = ["defaultwait01_loop", "battlewait01_loop", "defaultidle01", "wait01_loop"];
        if let Some(i) = wanted.iter().find_map(|w| clips.iter().position(|c| c.name.contains(w))) {
            self.active.insert(clips[i].kind, i);
        }
        for (i, c) in clips.iter().enumerate() {
            let base = c.name.split(" (").next().unwrap_or_default();
            if base == self.data.model.name {
                self.active.entry(c.kind).or_insert(i);
            }
        }
        self.playing = !self.active.is_empty();
    }
}

impl ModelView {
    pub fn new(state: &egui_wgpu::RenderState) -> Self {
        Self {
            renderer: Renderer::new(state.device.clone(), state.queue.clone()),
            texture: None,
            options: ViewOptions::default(),
            current: None,
            tab: Tab::Clips,
            clip_search: String::new(),
            speed: 1.0,
            looping: true,
        }
    }

    pub fn clear(&mut self) {
        self.current = None;
        self.renderer.set_model(None);
    }

    pub fn set(&mut self, data: LoadedModel, name: String, path: String, variant: usize) {
        self.renderer.set_model(Some(&data.model));
        let data = Arc::new(data);
        // Switching the variant keeps camera and animation.
        if let Some(c) = self.current.as_mut().filter(|c| c.path == path && c.name == name) {
            c.data = data;
            c.variant = variant;
            c.thumbs.clear();
            return;
        }
        let mut c = Current {
            data, name, path, variant, camera: Camera::default(), framed: false, active: BTreeMap::new(),
            time: 0.0, playing: false, thumbs: Vec::new(),
        };
        c.autoplay();
        self.current = Some(c);
        self.clip_search.clear();
    }

    pub fn play_clip(&mut self, name: &str) {
        if let Some(c) = &mut self.current
            && let Some(i) = c.data.clips.iter().position(|x| x.name.contains(name)) {
                c.active.clear();
                c.active.insert(c.data.clips[i].kind, i);
                (c.time, c.playing) = (0.0, true);
            }
    }

    pub fn show_side(&mut self, ui: &mut Ui) -> Option<Action> {
        let c = self.current.as_mut()?;
        let mut action = None;
        ui.label(egui::RichText::new(&c.name).size(17.0).strong());
        if c.data.variants.len() > 1 {
            let mut v = c.variant;
            let opts: Vec<_> = c.data.variants.iter().cloned().enumerate().collect();
            if theme::segmented(ui, &mut v, &opts) {
                action = Some(Action::Variant(v));
            }
        }
        let export = egui::Button::new("Als GLB exportieren (Godot)").min_size(vec2(ui.available_width(), 30.0));
        let hint = "Eine Datei mit Modell, Skelett, Texturen und allen Animationen";
        if ui.add(export).on_hover_text(hint).clicked() {
            let look = c.data.variants.get(c.variant).filter(|_| c.variant > 0);
            let name = look.map_or_else(|| c.name.clone(), |v| format!("{} {v}", c.name));
            action = Some(Action::Export(c.data.clone(), name));
        }
        let tabs = [
            (Tab::Clips, format!("Animationen {}", c.data.clips.len())),
            (Tab::Textures, format!("Texturen {}", c.data.model.textures.len())),
            (Tab::Info, "Info".into()),
        ];
        theme::segmented(ui, &mut self.tab, &tabs);
        ui.add_space(2.0);
        match self.tab {
            Tab::Clips => clip_list(ui, c, &mut self.clip_search),
            Tab::Textures => action = action.or(texture_grid(ui, c)),
            Tab::Info => info(ui, c),
        }
        action
    }

    pub fn show(&mut self, ui: &mut Ui, state: &egui_wgpu::RenderState) -> Option<Action> {
        let rect = ui.available_rect_before_wrap();
        let resp = ui.allocate_rect(rect, Sense::click_and_drag());
        let c = self.current.as_mut()?;
        let aspect = rect.width() / rect.height().max(1.0);

        if !c.framed || resp.double_clicked() {
            c.camera = Camera::frame(c.data.model.bounds(&c.pose()), aspect);
            c.framed = true;
        }
        navigate(ui, &resp, &mut c.camera);
        advance(ui, c, self.speed, self.looping);

        let scale = ui.ctx().pixels_per_point();
        let size = [(rect.width() * scale) as u32, (rect.height() * scale) as u32];
        let pose = c.pose();
        let (view, recreated) = self.renderer.render(&c.data.model, &pose, &c.camera, &self.options, size);
        let mut egui_renderer = state.renderer.write();
        let id = match self.texture {
            Some(id) => {
                if recreated {
                    egui_renderer.update_egui_texture_from_wgpu_texture(
                        &state.device, view, wgpu::FilterMode::Linear, id,
                    );
                }
                id
            }
            None => egui_renderer.register_native_texture(&state.device, view, wgpu::FilterMode::Linear),
        };
        drop(egui_renderer);
        self.texture = Some(id);
        let uv = Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
        ui.painter().image(id, rect, uv, egui::Color32::WHITE);

        let mut action = None;
        let place = |ui: &mut Ui, id: &str, align: egui::Align2, add: &mut dyn FnMut(&mut Ui)| {
            let offset = -align.to_sign() * 12.0;
            egui::Area::new(ui.scope_id().with(id))
                .order(egui::Order::Middle)
                .constrain_to(rect)
                .pivot(align)
                .fixed_pos(align.pos_in_rect(&rect) + offset)
                .show(ui.ctx(), |ui| theme::overlay().show(ui, |ui| add(ui)));
        };
        place(ui, "view_options", egui::Align2::RIGHT_TOP, &mut |ui| {
            ui.horizontal(|ui| {
                let o = &mut self.options;
                theme::toggle(ui, &mut o.textures, "Texturen");
                theme::toggle(ui, &mut o.wireframe, "Drahtgitter");
                theme::toggle(ui, &mut o.skeleton, "Skelett");
                theme::toggle(ui, &mut o.grid, "Raster");
                ui.separator();
                if ui.button("Zentrieren").on_hover_text("Auch per Doppelklick").clicked() {
                    c.framed = false;
                }
                if ui.button("Als PNG").clicked() {
                    action = Some(Action::Message(save_png(&self.renderer, &c.name)));
                }
            });
        });
        if let Some(main) = c.main_clip() {
            let width = (rect.width() - 48.0).clamp(300.0, 760.0);
            place(ui, "timeline", egui::Align2::CENTER_BOTTOM, &mut |ui| {
                ui.set_width(width);
                timeline(ui, c, main, &mut self.speed, &mut self.looping);
            });
        }
        action
    }
}

fn save_png(r: &Renderer, name: &str) -> String {
    let Some(path) = rfd::FileDialog::new().set_file_name(format!("{name}.png")).add_filter("PNG", &["png"]).save_file()
    else {
        return String::new();
    };
    match r.read_back().and_then(|i| Ok(i.save(&path)?)) {
        Ok(()) => format!("Gespeichert: {}", path.display()),
        Err(e) => format!("Fehler: {e:#}"),
    }
}

fn navigate(ui: &Ui, resp: &egui::Response, cam: &mut Camera) {
    let d = resp.drag_delta();
    let shift = ui.input(|i| i.modifiers.shift);
    if resp.dragged_by(egui::PointerButton::Primary) && !shift {
        cam.yaw -= d.x * 0.008;
        cam.pitch = (cam.pitch + d.y * 0.008).clamp(-1.54, 1.54);
    } else if resp.dragged() {
        let h = resp.rect.height().max(1.0);
        cam.pan([d.x / h, d.y / h]);
    }
    if resp.contains_pointer() {
        let (scroll, zoom) = ui.input(|i| (i.smooth_scroll_delta().y, i.zoom_delta()));
        let k = (-scroll * 0.0025).exp() / zoom;
        cam.distance = (cam.distance * k).clamp(cam.radius * 0.05, cam.radius * 30.0);
    }
}

fn advance(ui: &Ui, c: &mut Current, speed: f32, looping: bool) {
    let Some(main) = c.main_clip() else { return };
    let wants_keys = ui.ctx().egui_wants_keyboard_input();
    if !wants_keys && ui.input(|i| i.key_pressed(egui::Key::Space)) {
        c.playing = !c.playing;
    }
    if !c.playing {
        return;
    }
    let clip = &c.data.clips[main].clip;
    let length = clip.frames().max(1.0) / clip.fps();
    c.time += ui.input(|i| i.stable_dt).min(0.1) * speed;
    if c.time >= length {
        if looping {
            c.time %= length;
        } else {
            c.time = (clip.frames() - 1.0).max(0.0) / clip.fps();
            c.playing = false;
        }
    }
    ui.ctx().request_repaint();
}

fn timeline(ui: &mut Ui, c: &mut Current, main: usize, speed: &mut f32, looping: &mut bool) {
    let clip = c.data.clips[main].clip.clone();
    let last = (clip.frames() - 1.0).max(0.0);
    let mut frame = (c.time * clip.fps()).min(last);
    ui.horizontal(|ui| {
        if theme::play_button(ui, c.playing, vec2(40.0, 28.0)).clicked() {
            c.playing = !c.playing;
            if c.playing && frame >= last {
                c.time = 0.0;
            }
        }
        let tail = 232.0;
        ui.spacing_mut().slider_width = (ui.available_width() - tail).max(60.0);
        let slider = egui::Slider::new(&mut frame, 0.0..=last.max(0.001)).show_value(false).trailing_fill(true);
        if ui.add(slider).changed() {
            c.time = frame / clip.fps();
            c.playing = false;
        }
        ui.add_sized([78.0, 20.0], egui::Label::new(theme::muted(format!("{:.0} / {:.0}", frame, last))));
        theme::toggle(ui, looping, "Schleife");
        let drag = egui::DragValue::new(speed).range(0.05..=4.0).speed(0.01).fixed_decimals(2).suffix("×");
        ui.add_sized([58.0, 26.0], drag).on_hover_text("Geschwindigkeit (ziehen)");
    });
}

fn clip_list(ui: &mut Ui, c: &mut Current, search: &mut String) {
    if c.data.clips.is_empty() {
        ui.add_space(12.0);
        ui.label(theme::muted("Zu diesem Modell gibt es keine Animationen."));
        return;
    }
    if c.data.clips.len() > 12 {
        let edit = egui::TextEdit::singleline(search)
            .hint_text("Animation suchen …")
            .desired_width(f32::INFINITY)
            .margin(egui::Margin::symmetric(10, 6));
        ui.add(edit);
    }
    let needle = search.to_lowercase();
    let list: Vec<usize> =
        (0..c.data.clips.len()).filter(|&i| c.data.clips[i].name.to_lowercase().contains(&needle)).collect();
    ui.spacing_mut().item_spacing.y = 0.0;
    egui::ScrollArea::vertical().id_salt("clips").auto_shrink(false).show_rows(ui, 26.0, list.len(), |ui, range| {
        for &i in &list[range] {
            let (kind, on, label, detail) = {
                let x = &c.data.clips[i];
                let secs = x.clip.frames() / x.clip.fps();
                (x.kind, c.active.get(x.kind) == Some(&i), x.name.clone(), format!("{} · {secs:.1}s", x.kind))
            };
            if theme::row(ui, on, &label, &detail, 0.0).clicked() {
                if on {
                    c.active.remove(kind);
                } else {
                    c.active.insert(kind, i);
                    c.time = 0.0;
                    c.playing = true;
                }
            }
        }
    });
}

fn texture_grid(ui: &mut Ui, c: &mut Current) -> Option<Action> {
    if c.thumbs.is_empty() {
        c.thumbs = c
            .data
            .model
            .textures
            .iter()
            .map(|t| super::texture_view::upload(ui.ctx(), t, t.width <= 256))
            .collect();
    }
    let mut action = None;
    egui::ScrollArea::vertical().id_salt("model_textures").auto_shrink(false).show(ui, |ui| {
        let w = (ui.available_width() - 8.0) / 2.0;
        egui::Grid::new("thumbs").spacing(vec2(8.0, 8.0)).show(ui, |ui| {
            for (i, (t, h)) in c.data.model.textures.iter().zip(&c.thumbs).enumerate() {
                let (rect, resp) = ui.allocate_exact_size(vec2(w, w + 34.0), Sense::click());
                let fill = if resp.hovered() { theme::HOVER } else { theme::CARD };
                ui.painter().rect_filled(rect, theme::RADIUS, fill);
                let img = Rect::from_min_size(rect.min, vec2(w, w)).shrink(6.0);
                super::texture_view::paint(ui, h, t.width, t.height, img);
                let text = |ui: &Ui, y: f32, s: String, color| {
                    let p = ui.painter().with_clip_rect(rect.shrink2(vec2(6.0, 0.0)).intersect(ui.clip_rect()));
                    let at = egui::pos2(rect.left() + 7.0, rect.top() + w + y);
                    p.text(at, egui::Align2::LEFT_TOP, s, egui::FontId::proportional(11.0), color);
                };
                text(ui, -2.0, t.name.clone(), theme::TEXT);
                text(ui, 13.0, format!("{}×{} · {}", t.width, t.height, t.format), theme::MUTED);
                if resp.on_hover_text(&t.name).clicked() {
                    action = Some(Action::OpenTexture(i));
                }
                if i % 2 == 1 {
                    ui.end_row();
                }
            }
        });
    });
    action
}

fn info(ui: &mut Ui, c: &Current) {
    let m = &c.data.model;
    let (lo, hi) = m.bounds(&m.rest_pose());
    let size = hi - lo;
    let rows = [
        ("Interner Name", m.name.clone()),
        ("Eckpunkte", m.vertices.len().to_string()),
        ("Dreiecke", (m.indices.len() / 3).to_string()),
        ("Teilnetze", m.meshes.len().to_string()),
        ("Materialien", m.materials.len().to_string()),
        ("Texturen", m.textures.len().to_string()),
        ("Knochen", m.rest.len().to_string()),
        ("Größe", format!("{:.2} × {:.2} × {:.2}", size.x, size.y, size.z)),
    ];
    theme::card().show(ui, |ui| {
        egui::Grid::new("info").num_columns(2).spacing(vec2(16.0, 6.0)).show(ui, |ui| {
            for (k, v) in rows {
                ui.label(theme::muted(k));
                ui.label(v);
                ui.end_row();
            }
        });
    });
    ui.add_space(4.0);
    ui.label(theme::heading("PFAD"));
    ui.add(egui::Label::new(theme::muted(&c.path)).wrap().selectable(true));
    ui.add_space(6.0);
    ui.label(theme::heading("BEDIENUNG"));
    ui.label(theme::muted("Ziehen: drehen\nRechte Maustaste oder Umschalt: verschieben\nMausrad: zoomen\nDoppelklick: zentrieren\nLeertaste: Animation anhalten\nPfeiltasten: nächstes Element"));
}

/// Hands the texture of the current model to the texture viewer.
impl ModelView {
    pub fn texture(&self, i: usize) -> Option<pkm_rom_viewer::scene::Texture> {
        self.current.as_ref()?.data.model.textures.get(i).cloned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::testing::Driver;
    use eframe::egui::{PointerButton, pos2};
    use pkm_rom_viewer::scene::{Clip, Material, Model, NamedClip, Rig, TreeRig};

    struct Still(f32);
    impl Clip for Still {
        fn frames(&self) -> f32 {
            self.0
        }
        fn fps(&self) -> f32 {
            30.0
        }
        fn apply(&self, _: &Model, _: f32, _: &mut Pose) {}
        fn matches(&self, _: &Model) -> usize {
            1
        }
    }

    fn current() -> Current {
        let model = Model {
            name: "m".into(), vertices: Vec::new(), indices: Vec::new(), meshes: Vec::new(),
            materials: vec![Material::default()], textures: Vec::new(), joint_names: Vec::new(), rest: Vec::new(),
            rig: Rig::Tree(TreeRig::default()),
        };
        let clip = |name: &str, kind, n| NamedClip { name: name.into(), kind, clip: Arc::new(Still(n)) };
        let clips = vec![clip("a", "Skelett", 30.0), clip("b", "Skelett", 60.0), clip("c", "Material", 90.0)];
        Current {
            data: Arc::new(LoadedModel { model, clips, variants: Vec::new() }),
            name: "m".into(), path: "p".into(), variant: 0, camera: Camera::default(), framed: true,
            active: BTreeMap::new(), time: 0.0, playing: false, thumbs: Vec::new(),
        }
    }

    #[test]
    fn clips_of_different_kinds_run_together() {
        let mut c = current();
        let mut d = Driver::new();
        let mut search = String::new();
        let row = |i: usize| pos2(100.0, 13.0 + 26.0 * i as f32);
        for i in [0, 1, 2] {
            d.click(row(i), &mut |ui| clip_list(ui, &mut c, &mut search));
        }
        // "b" replaced "a"; "c" is another kind and was added.
        assert_eq!(c.active.values().copied().collect::<Vec<_>>(), [2, 1]);
        assert_eq!(c.main_clip(), Some(2));
        assert!(c.playing);
        d.click(row(2), &mut |ui| clip_list(ui, &mut c, &mut search));
        assert_eq!(c.main_clip(), Some(1));
    }

    #[test]
    fn dragging_orbits_and_pans() {
        let mut cam = Camera::default();
        let start = cam;
        let mut d = Driver::new();
        let view = |cam: &mut Camera, ui: &mut Ui| {
            let r = ui.allocate_rect(ui.max_rect(), Sense::click_and_drag());
            navigate(ui, &r, cam);
        };
        d.drag(pos2(100.0, 100.0), pos2(200.0, 100.0), PointerButton::Primary, &mut |ui| view(&mut cam, ui));
        assert!((cam.yaw - start.yaw).abs() > 0.3 && cam.target == start.target);
        let turned = cam;
        d.drag(pos2(100.0, 100.0), pos2(200.0, 100.0), PointerButton::Secondary, &mut |ui| view(&mut cam, ui));
        assert!(cam.yaw == turned.yaw && cam.target != turned.target);
    }

    #[test]
    fn playback_loops_or_stops() {
        for looping in [true, false] {
            let mut c = current();
            c.active.insert("Skelett", 0);
            c.playing = true;
            let mut d = Driver::new();
            for _ in 0..70 {
                d.frame(vec![], &mut |ui| advance(ui, &mut c, 1.0, looping));
            }
            assert_eq!(c.playing, looping);
            assert!(c.time < 1.0);
        }
    }
}
