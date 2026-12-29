//! Drives the real window by a list of steps, to try the program out without a
//! hand on the mouse: `--steps "idle;click:200,430;wait:30;shot:a"`.

use eframe::egui::{self, Event, Key, Modifiers, MouseWheelUnit, PointerButton, Pos2, TouchPhase, pos2, vec2};
use std::collections::VecDeque;
use std::path::PathBuf;

/// What to do in the next frame
#[derive(Clone, Debug, PartialEq)]
enum Step {
    Events(Vec<Event>),
    /// Frames without input
    Wait(usize),
    /// Until nothing is being loaded
    Idle,
    Shot(PathBuf),
}

pub struct Steps {
    list: VecDeque<Step>,
    /// Frames without anything being loaded
    quiet: usize,
}

/// Frames after which nothing more is expected to start
const QUIET: usize = 20;

fn button(pos: Pos2, button: PointerButton, pressed: bool) -> Event {
    Event::PointerButton { pos, button, pressed, modifiers: Modifiers::NONE }
}

fn step(text: &str) -> Option<Vec<Step>> {
    let (what, with) = text.trim().split_once(':').unwrap_or((text.trim(), ""));
    let n: Vec<f32> = with.split(',').filter_map(|n| n.trim().parse().ok()).collect();
    let at = |i: usize| Some(pos2(*n.get(i)?, *n.get(i + 1)?));
    let click = |pos: Pos2, b: PointerButton| {
        [vec![Event::PointerMoved(pos)], vec![button(pos, b, true)], vec![button(pos, b, false)]].map(Step::Events).to_vec()
    };
    Some(match what {
        "click" => click(at(0)?, PointerButton::Primary),
        "right" => click(at(0)?, PointerButton::Secondary),
        "double" => [click(at(0)?, PointerButton::Primary), click(at(0)?, PointerButton::Primary)].concat(),
        "move" => vec![Step::Events(vec![Event::PointerMoved(at(0)?)])],
        "drag" => {
            let (from, to) = (at(0)?, at(2)?);
            let way = (1..=8).map(|i| Step::Events(vec![Event::PointerMoved(from + (to - from) * (i as f32 / 8.0))]));
            let start = [vec![Event::PointerMoved(from)], vec![button(from, PointerButton::Primary, true)]].map(Step::Events);
            start.into_iter().chain(way).chain([Step::Events(vec![button(to, PointerButton::Primary, false)])]).collect()
        }
        "wheel" => {
            let turn = Event::MouseWheel { unit: MouseWheelUnit::Line, delta: vec2(0.0, *n.get(2)?), phase: TouchPhase::Move, source: egui::MouseWheelSource::Unknown, modifiers: Modifiers::NONE };
            vec![Step::Events(vec![Event::PointerMoved(at(0)?)]), Step::Events(vec![turn])]
        }
        "key" => {
            let key = Key::from_name(with)?;
            [true, false].map(|pressed| Step::Events(vec![Event::Key { key, physical_key: None, pressed, repeat: false, modifiers: Modifiers::NONE }])).to_vec()
        }
        "text" => vec![Step::Events(vec![Event::Text(with.to_owned())])],
        "wait" => vec![Step::Wait(*n.first()? as usize)],
        "idle" => vec![Step::Idle],
        "shot" => vec![Step::Shot(with.into())],
        _ => return None,
    })
}

impl Steps {
    pub fn parse(text: &str) -> Result<Self, String> {
        let list = text.split(';').filter(|s| !s.trim().is_empty()).map(|s| step(s).ok_or_else(|| s.to_owned())).collect::<Result<Vec<_>, _>>()?;
        Ok(Self { list: list.concat().into(), quiet: 0 })
    }

    /// Replaces the input of a frame. `busy` tells whether something is being loaded.
    pub fn play(&mut self, ctx: &egui::Context, input: &mut egui::RawInput, busy: bool) {
        // The hand at the real mouse must not interfere.
        input.events.clear();
        input.focused = true;
        ctx.request_repaint();
        self.quiet = if busy { 0 } else { self.quiet + 1 };
        match self.list.front_mut() {
            Some(Step::Events(e)) => input.events = std::mem::take(e),
            Some(Step::Wait(n)) if *n > 0 => {
                *n -= 1;
                return;
            }
            Some(Step::Idle) if self.quiet < QUIET => return,
            Some(Step::Shot(path)) => {
                let path = path.clone();
                save_window(ctx, path, || {});
            }
            Some(_) => {}
            None => ctx.send_viewport_cmd(egui::ViewportCommand::Close),
        }
        self.list.pop_front();
        self.quiet = 0;
    }
}

/// Saves a picture of the whole window, then calls `done`.
pub fn save_window(ctx: &egui::Context, path: PathBuf, done: impl Fn() + Send + Sync + 'static) {
    ctx.request_screenshot(move |img| {
        let px = img.pixels().iter().flat_map(|c| c.to_array()).collect();
        let [w, h] = img.resolution().map(|v| v as u32);
        if let Some(i) = image::RgbaImage::from_raw(w, h, px) {
            let _ = i.save(&path);
        }
        done();
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steps_become_input() {
        let s = Steps::parse("idle; click:10,20;wait:3;key:Space;shot:a.png").unwrap();
        let list: Vec<_> = s.list.into_iter().collect();
        assert_eq!((list.len(), &list[0], &list[4]), (8, &Step::Idle, &Step::Wait(3)));
        assert_eq!(list[2], Step::Events(vec![button(pos2(10.0, 20.0), PointerButton::Primary, true)]));
        assert_eq!(Steps::parse("click:10").err().as_deref(), Some("click:10"));
        assert_eq!(Steps::parse("jump:1,2").err().as_deref(), Some("jump:1,2"));
    }
}
