//! Draws tiles, sprites and screens of the console.

use crate::scene::Texture;

pub type Color = [u8; 4];

/// Colors of 5 bits each. The first of every 16 is transparent.
pub fn colors(d: &[u8]) -> Vec<Color> {
    let wide = |v: u16| ((v & 31) << 3 | (v & 31) >> 2) as u8;
    let read = |(i, b): (usize, &[u8; 2])| {
        let v = u16::from_le_bytes(*b);
        [wide(v), wide(v >> 5), wide(v >> 10), if i % 16 == 0 { 0 } else { 255 }]
    };
    d.as_chunks::<2>().0.iter().enumerate().map(read).collect()
}

/// Whether the data can be colors: the highest bit is unused.
pub fn are_colors(d: &[u8]) -> bool {
    d.len() >= 32 && d.as_chunks::<2>().0.iter().all(|b| b[1] < 0x80) && d.iter().any(|b| *b != d[0])
}

/// Picture that parts are drawn onto
pub struct Canvas {
    pub width: usize,
    pub height: usize,
    pub pixels: Vec<Color>,
}

/// How one tile is drawn
#[derive(Clone, Copy, Default)]
pub struct Look {
    /// First color
    pub bank: usize,
    /// 256 instead of 16 colors
    pub deep: bool,
    pub flip: (bool, bool),
}

impl Canvas {
    pub fn new(width: usize, height: usize) -> Self {
        Self { width, height, pixels: vec![[0; 4]; width * height] }
    }

    pub fn filled(mut self, color: Color) -> Self {
        self.pixels.fill(color);
        self
    }

    /// Draws tile number `tile`. Tiles outside the data stay transparent.
    pub fn tile(&mut self, tiles: &[u8], tile: usize, colors: &[Color], look: Look, x: usize, y: usize) {
        let size = if look.deep { 64 } else { 32 };
        let Some(d) = tiles.get(tile * size..(tile + 1) * size) else { return };
        for i in 0..64 {
            let index = match look.deep {
                true => d[i],
                false => d[i / 2] >> (4 * (i % 2)) & 15,
            };
            if index == 0 {
                continue;
            }
            let (mut px, mut py) = (i % 8, i / 8);
            if look.flip.0 {
                px = 7 - px;
            }
            if look.flip.1 {
                py = 7 - py;
            }
            let (px, py) = (x + px, y + py);
            if px < self.width && py < self.height
                && let Some(c) = colors.get(look.bank + index as usize)
            {
                self.pixels[py * self.width + px] = [c[0], c[1], c[2], 255];
            }
        }
    }

    /// Draws one entry of a screen: tile, mirroring and group of colors.
    /// `first` is the number of the first tile and the first group.
    pub fn entry(&mut self, tiles: &[u8], v: u16, colors: &[Color], first: (usize, usize), x: usize, y: usize) {
        let flip = (v & 0x400 != 0, v & 0x800 != 0);
        let Some(bank) = (v as usize >> 12).checked_sub(first.1) else { return };
        if let Some(tile) = (v as usize & 0x3FF).checked_sub(first.0) {
            self.tile(tiles, tile, colors, Look { bank: 16 * bank, deep: false, flip }, x, y);
        }
    }

    pub fn texture(self, name: &str, format: &str) -> Texture {
        Texture {
            name: name.into(),
            width: self.width as u32,
            height: self.height as u32,
            rgba: self.pixels.into_flattened(),
            format: format.into(),
        }
    }

    /// Cuts away empty rows and columns in units of 8 pixels at the right and
    /// the lower edge.
    pub fn trimmed(self) -> Self {
        let used = |x: usize, y: usize| self.pixels[y * self.width + x][3] != 0;
        let height = (0..self.height).rev().find(|&y| (0..self.width).any(|x| used(x, y))).map_or(8, |y| y + 1);
        let width = (0..self.width).rev().find(|&x| (0..height).any(|y| used(x, y))).map_or(8, |x| x + 1);
        let (width, height) = (width.next_multiple_of(8).min(self.width), height.next_multiple_of(8).min(self.height));
        let pixels = (0..height).flat_map(|y| self.pixels[y * self.width..][..width].to_vec()).collect();
        Self { width, height, pixels }
    }
}

/// Pictures of `size` tiles each whose tiles follow one another, side by side
/// in rows of at most `columns`
pub fn frames(tiles: &[u8], (w, h): (usize, usize), columns: usize, colors: &[Color]) -> Canvas {
    let tile_count = tiles.len() / 32;
    let count = tile_count.div_ceil((w * h).max(1)).max(1);
    let columns = columns.clamp(1, count);
    let mut c = Canvas::new(8 * w * columns, 8 * h * count.div_ceil(columns));
    for t in 0..tile_count {
        let (frame, t_in) = (t / (w * h), t % (w * h));
        let (x, y) = (frame % columns * w + t_in % w, frame / columns * h + t_in / w);
        c.tile(tiles, t, colors, Look::default(), 8 * x, 8 * y);
    }
    c
}

/// Size in tiles by the shape and size of a sprite
pub fn object_size(shape: u16, size: u16) -> Option<(usize, usize)> {
    const SQUARE: [(usize, usize); 4] = [(1, 1), (2, 2), (4, 4), (8, 8)];
    const WIDE: [(usize, usize); 4] = [(2, 1), (4, 1), (4, 2), (8, 4)];
    let i = size as usize & 3;
    match shape {
        0 => Some(SQUARE[i]),
        1 => Some(WIDE[i]),
        2 => Some((WIDE[i].1, WIDE[i].0)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colors_are_converted() {
        let c = colors(&[0xFF, 0x7F, 0x1F, 0, 0, 0x7C]);
        assert_eq!(c, [[255, 255, 255, 0], [255, 0, 0, 255], [0, 0, 255, 255]]);
        assert!(!are_colors(&[0x80; 32]) && !are_colors(&[0; 32]) && !are_colors(&[1, 0]));
    }

    #[test]
    fn tiles_are_drawn_mirrored_and_with_their_colors() {
        let mut tiles = vec![0; 64];
        tiles[32] = 0x21;
        let palette: Vec<Color> = (0..32).map(|i| [i, 0, 0, 255]).collect();
        let mut c = Canvas::new(8, 8);
        c.entry(&tiles, 1 | 0x400 | 6 << 12, &palette, (0, 5), 0, 0);
        assert_eq!((c.pixels[7], c.pixels[6], c.pixels[0]), ([17, 0, 0, 255], [18, 0, 0, 255], [0; 4]));
        // Tiles and colors that do not exist
        c.entry(&tiles, 9, &palette, (0, 0), 0, 0);
        c.entry(&tiles, 1, &palette, (2, 0), 0, 0);
        c.tile(&tiles, 1, &[], Look::default(), 0, 0);
        assert_eq!(c.pixels[0], [0; 4]);
    }

    #[test]
    fn frames_stand_side_by_side() {
        let palette: Vec<Color> = (0..16).map(|i| [i, 0, 0, 255]).collect();
        let mut tiles = vec![0; 32 * 6];
        // Second row of the second picture
        tiles[3 * 32] = 5;
        let c = frames(&tiles, (1, 2), 2, &palette);
        assert_eq!((c.width, c.height), (16, 32));
        assert_eq!(c.pixels[8 * 16 + 8], [5, 0, 0, 255]);
        let c = c.trimmed();
        assert_eq!((c.width, c.height), (16, 16));
        assert_eq!((object_size(1, 3), object_size(2, 0), object_size(3, 0)), (Some((8, 4)), Some((1, 2)), None));
    }
}
