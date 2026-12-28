//! The Poké Ball of the program, drawn at any size. Also compiled into the
//! build script, which puts it into the exe, so it only uses the standard
//! library.

type Color = [f32; 3];

const RED: Color = [0.89, 0.19, 0.24];
const WHITE: Color = [0.96, 0.96, 0.97];
const INK: Color = [0.10, 0.10, 0.13];

/// Color and opacity at a point, with the middle at 0 and the edge at 1
fn at(x: f32, y: f32, line: f32) -> (Color, f32) {
    let r = x.hypot(y);
    if r > 1.0 {
        return (INK, 0.0);
    }
    let button = r / 0.36;
    let color = match () {
        _ if r > 1.0 - line => INK,
        _ if button < 0.52 => WHITE,
        _ if button < 0.52 + line * 0.55 => [0.62, 0.63, 0.67],
        _ if button < 0.92 => WHITE,
        _ if button < 0.92 + line * 2.3 => INK,
        _ if y.abs() < line * 0.62 => INK,
        // Light from the top left, a shadow at the opposite edge
        _ => {
            let base = if y < 0.0 { RED } else { WHITE };
            let shine = (1.0 - (x + 0.42).hypot(y + 0.5) / 0.55).max(0.0) * if y < 0.0 { 0.55 } else { 0.0 };
            let shade = 1.0 - 0.26 * ((x * 0.6 + y * 0.8 + r) / 2.0).max(0.0).powi(2);
            base.map(|c| (c * shade) * (1.0 - shine) + shine)
        }
    };
    (color, 1.0)
}

/// RGBA pixels, top row first
pub fn pokeball(size: u32) -> Vec<u8> {
    const STEPS: u32 = 6;
    // The outline must not vanish in small pictures.
    let line = (2.6 / size as f32).max(0.115);
    let radius = size as f32 * 0.5 - (size as f32 * 0.02).min(2.0);
    let mut out = Vec::with_capacity((size * size * 4) as usize);
    for py in 0..size {
        for px in 0..size {
            let (mut sum, mut alpha) = ([0.0; 3], 0.0);
            for s in 0..STEPS * STEPS {
                let pos = |p: u32, k: u32| (p as f32 + (k as f32 + 0.5) / STEPS as f32 - size as f32 * 0.5) / radius;
                let (c, a) = at(pos(px, s % STEPS), pos(py, s / STEPS), line);
                (0..3).for_each(|k| sum[k] += c[k] * a);
                alpha += a;
            }
            let byte = |v: f32| (v * 255.0).round() as u8;
            out.extend(sum.map(|v| byte(v / f32::max(alpha, 1.0))));
            out.push(byte(alpha / (STEPS * STEPS) as f32));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn red_above_white_on_clear_ground() {
        let d = pokeball(64);
        let p = |x: usize, y: usize| &d[4 * (y * 64 + x)..][..4];
        assert_eq!(d.len(), 64 * 64 * 4);
        assert_eq!(p(0, 0)[3], 0);
        assert!(p(32, 12)[0] > 180 && p(32, 12)[1] < 140);
        assert!(p(32, 54).iter().all(|v| *v > 170));
        assert!(p(8, 32)[0] < 60 && p(32, 32)[0] > 220);
    }
}
