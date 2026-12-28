//! Ground and walls that mix two textures. The viewer knows only one per
//! material, so the second one becomes a transparent layer at the same place.

use super::files::At;
use super::material::Cover;
use crate::scene::{Texture, Vertex};
use std::collections::HashMap;
use std::sync::Arc;

/// Material of the layer on top and where it can be seen
#[derive(Clone)]
pub struct Ground {
    pub plan: usize,
    pub cover: Option<Cover>,
    pub picture: Option<Arc<Texture>>,
}

/// Pictures of covers that are already loaded
pub type Pictures = HashMap<At, Option<Arc<Texture>>>;

/// A vertex with everything that decides about the layer on top
#[derive(Clone, Copy)]
pub struct Corner {
    pub vertex: Vertex,
    pub sheets: [[f32; 2]; 2],
    pub share: f32,
}

/// Triangles of both layers, three vertices each
#[derive(Default)]
pub struct Cut {
    pub base: Vec<Vertex>,
    pub top: Vec<Vertex>,
}

/// Vertex colors hold the shadows of corners. The game brightens them again.
pub fn shade(c: [f32; 4]) -> [f32; 4] {
    // The factor counts light, colors are stored as people see them.
    let soft = |v: f32| (0.5 + 0.5 * v.clamp(0.0, 1.0)).powf(1.0 / 2.2);
    [soft(c[0]), soft(c[1]), soft(c[2]), 1.0]
}

/// Most parts an edge is cut into, and pixels of the picture for each
const CUTS: f32 = 8.0;
const PIXELS: f32 = 16.0;

impl Ground {
    /// Share of the top layer. Coordinates count from the top already.
    fn share(&self, c: &Corner) -> f32 {
        match (&self.cover, &self.picture) {
            (Some(Cover::Corners), _) => c.share,
            (Some(Cover::Picture { sheet, scale, offset, .. }), Some(t)) => {
                let [u, v] = c.sheets[*sheet];
                let (u, v) = (u * scale[0] + offset[0], (1.0 - v) * scale[1] + offset[1]);
                let place = |v: f32, n: u32| ((v.rem_euclid(1.0) * n as f32) as usize).min(n.max(1) as usize - 1);
                let (x, y) = (place(u, t.width), place(1.0 - v, t.height));
                t.rgba.get((y * t.width as usize + x) * 4).map_or(0.0, |v| *v as f32 / 255.0)
            }
            _ => 0.0,
        }
    }

    /// Edges of the triangle in pixels of the picture
    fn size(&self, t: &[Corner; 3]) -> f32 {
        let (Some(Cover::Picture { sheet, scale, .. }), Some(p)) = (&self.cover, &self.picture) else { return 0.0 };
        let edge = |a: usize, b: usize| {
            let d = |k: usize, n: u32| (t[a].sheets[*sheet][k] - t[b].sheets[*sheet][k]) * scale[k] * n as f32;
            d(0, p.width).hypot(d(1, p.height))
        };
        edge(0, 1).max(edge(1, 2)).max(edge(2, 0))
    }

    /// Cuts triangles where the picture changes inside of them. Parts with
    /// bones stay whole, because their corners move.
    pub fn cut(&self, part: &[u32], corners: &HashMap<u32, Corner>, whole: bool) -> Cut {
        let mut out = Cut::default();
        for t in part.as_chunks::<3>().0 {
            let [Some(a), Some(b), Some(c)] = t.map(|i| corners.get(&i).copied()) else { continue };
            let t = [a, b, c];
            let size = self.size(&t);
            let probe = |n: usize| -> Vec<f32> { places(n).map(|w| self.share(&mix(&t, w))).collect() };
            let mut n = 1;
            if size > PIXELS && !whole {
                let list = probe(8);
                let (low, high) = list.iter().fold((1.0f32, 0.0f32), |(l, h), v| (l.min(*v), h.max(*v)));
                if high - low > 0.05 {
                    n = (size / PIXELS).ceil().min(CUTS) as usize;
                }
            }
            let list: Vec<Corner> = places(n).map(|w| mix(&t, w)).collect();
            for t in pieces(n) {
                let t = t.map(|i| list[i]);
                out.base.extend(t.map(|c| c.vertex));
                let shares = t.map(|c| self.share(&c));
                if shares.iter().any(|s| *s > 0.01) {
                    out.top.extend([0, 1, 2].map(|i| {
                        let mut v = t[i].vertex;
                        v.color[3] = shares[i];
                        v
                    }));
                }
            }
        }
        out
    }
}

/// Weights of the corners at all points of a triangle cut into `n` rows
fn places(n: usize) -> impl Iterator<Item = [f32; 3]> {
    let part = move |i: usize| i as f32 / n as f32;
    (0..=n).flat_map(move |y| (0..=n - y).map(move |x| [1.0 - part(x) - part(y), part(x), part(y)]))
}

/// Triangles between these points
fn pieces(n: usize) -> Vec<[usize; 3]> {
    // Every row has one point less than the one before.
    let at = |x: usize, y: usize| y * (n + 1) - y * y.saturating_sub(1) / 2 + x;
    let mut out = Vec::with_capacity(n * n);
    for y in 0..n {
        for x in 0..n - y {
            out.push([at(x, y), at(x + 1, y), at(x, y + 1)]);
            if x + y + 1 < n {
                out.push([at(x + 1, y), at(x + 1, y + 1), at(x, y + 1)]);
            }
        }
    }
    out
}

fn mix(t: &[Corner; 3], w: [f32; 3]) -> Corner {
    let blend = |f: &dyn Fn(&Corner) -> f32| f(&t[0]) * w[0] + f(&t[1]) * w[1] + f(&t[2]) * w[2];
    let mut out = t[0];
    for k in 0..3 {
        out.vertex.pos[k] = blend(&|c| c.vertex.pos[k]);
        out.vertex.normal[k] = blend(&|c| c.vertex.normal[k]);
    }
    for k in 0..2 {
        out.vertex.uv[k] = blend(&|c| c.vertex.uv[k]);
        out.sheets.iter_mut().enumerate().for_each(|(s, v)| v[k] = blend(&|c| c.sheets[s][k]));
    }
    out.vertex.color = std::array::from_fn(|k| blend(&|c| c.vertex.color[k]));
    out.share = blend(&|c| c.share);
    // At a corner itself its bones count.
    if let Some(i) = w.iter().position(|w| *w > 0.99) {
        (out.vertex.joints, out.vertex.weights) = (t[i].vertex.joints, t[i].vertex.weights);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn corner(u: f32, v: f32, share: f32) -> Corner {
        Corner { vertex: Vertex { pos: [u, 0.0, v], ..Default::default() }, sheets: [[u, v]; 2], share }
    }

    #[test]
    fn triangles_are_cut_without_gaps() {
        for n in 1..6 {
            let list = pieces(n);
            assert_eq!(list.len(), n * n);
            let points: Vec<_> = places(n).collect();
            assert!(list.iter().flatten().all(|i| *i < points.len()));
            // All pieces are of the same size and side.
            let area = |t: &[usize; 3]| {
                let [a, b, c] = t.map(|i| points[i]);
                (b[1] - a[1]) * (c[2] - a[2]) - (c[1] - a[1]) * (b[2] - a[2])
            };
            assert!(list.iter().all(|t| (area(t) * (n * n) as f32 - 1.0).abs() < 1e-3));
        }
    }

    #[test]
    fn layers_lie_where_the_picture_is_bright() {
        // The left half of the picture is dark, the right one bright.
        let rgba = (0..64 * 64).flat_map(|i| [if i % 64 < 32 { 0 } else { 255 }, 0, 0, 255]).collect();
        let picture = Texture { width: 64, height: 64, rgba, ..Default::default() };
        let cover = Cover::Picture { picture: At { file: 0, id: 1 }, sheet: 1, scale: [1.0; 2], offset: [0.0; 2] };
        let g = Ground { plan: 0, cover: Some(cover), picture: Some(Arc::new(picture)) };
        let corners: HashMap<u32, Corner> = [(0, corner(0.01, 0.01, 0.0)), (1, corner(0.99, 0.01, 0.0)), (2, corner(0.01, 0.99, 0.0))].into();
        let cut = g.cut(&[0, 1, 2], &corners, false);
        assert!(cut.base.len() > cut.top.len() && !cut.top.is_empty());
        assert!(cut.top.iter().all(|v| (v.color[3] > 0.5) == (v.pos[0] >= 0.5)));
        assert_eq!(g.cut(&[0, 1, 2], &corners, true).base.len(), 3);
        // Without a picture the corners decide.
        let g = Ground { plan: 0, cover: Some(Cover::Corners), picture: None };
        let none = [0, 1, 2].map(|i| (i, corner(0.0, 0.0, 0.0))).into();
        assert!(g.cut(&[0, 1, 2], &none, false).top.is_empty());
        let corners = [(0, corner(0.0, 0.0, 1.0)), (1, corner(1.0, 0.0, 0.0)), (2, corner(0.0, 1.0, 0.0))].into();
        assert_eq!(g.cut(&[0, 1, 2], &corners, false).top.iter().map(|v| v.color[3]).collect::<Vec<_>>(), [1.0, 0.0, 0.0]);
    }
}
