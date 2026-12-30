//! The drawing, pixel by pixel, in the memory the window manager shows.

use super::png::Picture;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Area {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Area {
    pub fn new(x: i32, y: i32, w: i32, h: i32) -> Self {
        Self { x, y, w, h }
    }

    pub fn has(&self, x: f32, y: f32) -> bool {
        let (left, top) = (self.x as f32, self.y as f32);
        x >= left && y >= top && x < left + self.w as f32 && y < top + self.h as f32
    }

    /// The same area with `by` less on each side.
    pub fn inset(&self, by: i32) -> Self {
        Self::new(self.x + by, self.y + by, self.w - by * 2, self.h - by * 2)
    }

    /// Only the part that is also in `other`.
    pub fn within(&self, other: Self) -> Self {
        let (x, y) = (self.x.max(other.x), self.y.max(other.y));
        let right = self.right().min(other.right());
        let below = self.below().min(other.below());
        Self::new(x, y, (right - x).max(0), (below - y).max(0))
    }

    pub fn right(&self) -> i32 {
        self.x + self.w
    }

    pub fn below(&self) -> i32 {
        self.y + self.h
    }

    pub fn meet(&self, other: &Self) -> Self {
        let (x, y) = (self.x.max(other.x), self.y.max(other.y));
        let right = (self.x + self.w).min(other.x + other.w);
        let bottom = (self.y + self.h).min(other.y + other.h);
        Self::new(x, y, (right - x).max(0), (bottom - y).max(0))
    }
}

pub struct Canvas<'a> {
    pub dots: &'a mut [u32],
    pub wide: i32,
    pub clip: Area,
}

/// Blends `over` into `under`, with a weight from 0 to 255.
pub fn blend(under: u32, over: u32, weight: u32) -> u32 {
    let mix = |shift: u32| {
        let (a, b) = (under >> shift & 0xFF, over >> shift & 0xFF);
        ((a * (255 - weight) + b * weight + 127) / 255) << shift
    };
    0xFF00_0000 | mix(16) | mix(8) | mix(0)
}

impl<'a> Canvas<'a> {
    pub fn new(dots: &'a mut [u32], wide: i32, high: i32) -> Self {
        assert!(dots.len() >= (wide * high) as usize);
        Self {
            dots,
            wide,
            clip: Area::new(0, 0, wide, high),
        }
    }

    pub fn fill(&mut self, area: Area, color: u32) {
        let area = area.meet(&self.clip);
        for y in area.y..area.y + area.h {
            let start = (y * self.wide + area.x) as usize;
            self.dots[start..start + area.w as usize].fill(0xFF00_0000 | color);
        }
    }

    pub fn dot(&mut self, x: i32, y: i32, color: u32, weight: u32) {
        if weight > 0 && self.clip.has(x as f32, y as f32) {
            let dot = &mut self.dots[(y * self.wide + x) as usize];
            *dot = blend(*dot, color, weight);
        }
    }

    /// Puts an image with its corner at `x`, `y`.
    pub fn image(&mut self, picture: &Picture, (left, top): (i32, i32)) {
        let area = Area::new(left, top, picture.wide, picture.high).meet(&self.clip);
        for y in area.y..area.y + area.h {
            let own = ((y - top) * picture.wide + area.x - left) as usize;
            let own = &picture.dots[own..][..area.w as usize];
            let start = (y * self.wide + area.x) as usize;
            for (dot, over) in self.dots[start..].iter_mut().zip(own) {
                // The colors of the image already come with their weight.
                let rest = 255 - (over >> 24);
                let mix = |shift: u32| {
                    let sum = (over >> shift & 0xFF) * 255 + (*dot >> shift & 0xFF) * rest;
                    ((sum + 127) / 255).min(255) << shift
                };
                *dot = 0xFF00_0000 | mix(16) | mix(8) | mix(0);
            }
        }
    }

    /// Paints the pixels of `area` by the distance to the edge of the shape, negative on the inside. This is what keeps corners and slanted lines free of jagged edges.
    pub fn shape(&mut self, area: Area, color: u32, distance: impl Fn(f32, f32) -> f32) {
        let area = area.meet(&self.clip);
        for y in area.y..area.y + area.h {
            for x in area.x..area.x + area.w {
                let inside = 0.5 - distance(x as f32 + 0.5, y as f32 + 0.5);
                self.dot(x, y, color, (inside.clamp(0.0, 1.0) * 255.0) as u32);
            }
        }
    }

    pub fn round(&mut self, area: Area, radius: f32, color: u32) {
        // Only the corners need the math.
        let edge = (radius.ceil() as i32).min(area.h / 2);
        self.fill(
            Area::new(area.x, area.y + edge, area.w, area.h - edge * 2),
            color,
        );
        for y in [area.y, area.y + area.h - edge] {
            let strip = Area::new(area.x, y, area.w, edge);
            self.shape(strip, color, round(area, radius));
        }
    }

    pub fn outline(&mut self, area: Area, radius: f32, thick: f32, color: u32) {
        let edge = round(area, radius);
        let line = |x, y| {
            let d = edge(x, y);
            d.max(-d - thick)
        };
        // The middle has nothing to paint, and in a whole window it is hundreds of thousands of calculations.
        let near = radius.max(thick).ceil() as i32 + 1;
        let (w, h) = (near.min(area.w), near.min(area.h));
        let other = near.min(area.w - w);
        let middle = (area.y + h, (area.h - h * 2).max(0));
        for part in [
            Area::new(area.x, area.y, area.w, h),
            Area::new(area.x, middle.0, w, middle.1),
            Area::new(area.right() - other, middle.0, other, middle.1),
            Area::new(area.x, middle.0 + middle.1, area.w, area.h - h - middle.1),
        ] {
            self.shape(part, color, line);
        }
    }

    /// Fills a shape made of closed lines. Each pixel is split in four in height, and in width the math is exact.
    pub fn figure(&mut self, lines: &[[(f32, f32); 2]], color: u32) {
        const PARTS: i32 = 4;
        let (mut top, mut end) = (f32::MAX, f32::MIN);
        let (mut left, mut right) = (f32::MAX, f32::MIN);
        for (x, y) in lines.iter().flatten() {
            (top, end) = (top.min(*y), end.max(*y));
            (left, right) = (left.min(*x), right.max(*x));
        }
        let from = (left as i32).max(self.clip.x);
        let across = from..(right.ceil() as i32).min(self.clip.right()).max(from);
        let rows = (top as i32).max(self.clip.y)..(end.ceil() as i32).min(self.clip.below());
        let mut weights = vec![0f32; across.len()];
        let mut cuts: Vec<(f32, i32)> = Vec::new();
        for row in rows {
            weights.fill(0.0);
            for part in 0..PARTS {
                let y = row as f32 + (part as f32 + 0.5) / PARTS as f32;
                cuts.clear();
                for [(x0, y0), (x1, y1)] in lines {
                    if (*y0 <= y) != (*y1 <= y) {
                        let x = x0 + (y - y0) * (x1 - x0) / (y1 - y0);
                        cuts.push((x, if y1 > y0 { 1 } else { -1 }));
                    }
                }
                cuts.sort_by(|a, b| a.0.total_cmp(&b.0));
                let mut depth = 0;
                for pair in cuts.windows(2) {
                    depth += pair[0].1;
                    if depth != 0 {
                        let (start, end) = (pair[0].0 - from as f32, pair[1].0 - from as f32);
                        cover(&mut weights, start, end, 1.0 / PARTS as f32);
                    }
                }
            }
            for (x, weight) in across.clone().zip(&weights) {
                let weight = weight.min(1.0) * 255.0;
                self.dot(x, row, color, weight as u32);
            }
        }
    }

    /// Covers everything with a half transparent color, with a weight from 0 to 255.
    pub fn veil(&mut self, color: u32, weight: u32) {
        for y in self.clip.y..self.clip.below() {
            for x in self.clip.x..self.clip.right() {
                self.dot(x, y, color, weight);
            }
        }
    }

    /// Makes transparent what is outside the rounded corners. It comes last, on a buffer the window manager blends with what is behind.
    pub fn cut(&mut self, area: Area, radius: f32, is_whole: bool) {
        let edge = radius.ceil() as i32;
        let distance = round(area, radius);
        let below = area.below() - edge;
        for y in area.y..area.below() {
            if y >= area.y + edge && (y < below || !is_whole) {
                continue;
            }
            for x in (area.x..area.x + edge).chain(area.right() - edge..area.right()) {
                let inside = (0.5 - distance(x as f32 + 0.5, y as f32 + 0.5)).clamp(0.0, 1.0);
                let dot = &mut self.dots[(y * self.wide + x) as usize];
                let part = |shift: u32| ((*dot >> shift & 0xFF) as f32 * inside) as u32;
                *dot = ((inside * 255.0) as u32) << 24 | part(16) << 16 | part(8) << 8 | part(0);
            }
        }
    }
}

/// Adds `weight` to the pixels between `from` and `to`, and to the ones at the ends only their share.
fn cover(weights: &mut [f32], from: f32, to: f32, weight: f32) {
    let (from, to) = (from.max(0.0), to.min(weights.len() as f32));
    let mut x = from;
    while x < to {
        let next = (x.floor() + 1.0).min(to);
        weights[x as usize] += (next - x) * weight;
        x = next;
    }
}

fn round(area: Area, radius: f32) -> impl Fn(f32, f32) -> f32 {
    let half = (area.w as f32 / 2.0, area.h as f32 / 2.0);
    let center = (area.x as f32 + half.0, area.y as f32 + half.1);
    move |x, y| {
        let dx = (x - center.0).abs() - half.0 + radius;
        let dy = (y - center.1).abs() - half.1 + radius;
        dx.max(0.0).hypot(dy.max(0.0)) + dx.max(dy).min(0.0) - radius
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn image_covers_only_its_own_area_inside_the_clip() {
        let picture = Picture {
            dots: vec![0xFFFF_FFFF, 0x8040_4040, 0, 0xFF01_0203],
            wide: 2,
            high: 2,
        };
        let mut dots = [0xFF20_2020; 16];
        let mut canvas = Canvas::new(&mut dots, 4, 4);
        canvas.image(&picture, (1, 1));
        canvas.image(&picture, (3, 3));
        canvas.image(&picture, (-1, -9));
        canvas.clip = Area::new(0, 0, 1, 1);
        canvas.image(&picture, (-1, 0));
        assert_eq!(
            [dots[5], dots[6], dots[9], dots[10]],
            [0xFFFF_FFFF, 0xFF50_5050, 0xFF20_2020, 0xFF01_0203]
        );
        assert_eq!(
            [dots[15], dots[0], dots[1]],
            [0xFFFF_FFFF, 0xFF50_5050, 0xFF20_2020]
        );
    }

    #[test]
    fn nothing_leaves_the_clip() {
        let mut dots = vec![0u32; 40 * 30];
        let mut canvas = Canvas::new(&mut dots, 40, 30);
        canvas.clip = Area::new(10, 5, 12, 9);
        canvas.fill(Area::new(-50, -50, 500, 500), 0x112233);
        canvas.round(Area::new(-3, 2, 60, 26), 6.0, 0x445566);
        canvas.outline(Area::new(8, 4, 30, 25), 6.0, 1.0, 0xFFFFFF);
        canvas.figure(
            &[
                [(-9.0, -9.0), (70.0, 9.0)],
                [(70.0, 9.0), (3.0, 60.0)],
                [(3.0, 60.0), (-9.0, -9.0)],
            ],
            0xFF0000,
        );
        let clip = canvas.clip;
        for (at, dot) in dots.iter().enumerate() {
            let (x, y) = (at as f32 % 40.0, (at / 40) as f32);
            assert_eq!(*dot != 0, clip.has(x.floor(), y), "{x} {y}");
        }
    }

    #[test]
    fn outline_is_the_same_without_computing_the_middle() {
        for (w, h) in [(38, 28), (5, 28), (38, 3), (12, 12)] {
            for (radius, thick) in [(0.0, 1.0), (6.0, 1.0), (6.0, 2.0), (4.5, 1.5)] {
                let area = Area::new(1, 1, w, h);
                let (mut quick, mut whole) = (vec![0u32; 1200], vec![0u32; 1200]);
                Canvas::new(&mut quick, 40, 30).outline(area, radius, thick, 0xFFFFFF);
                let edge = round(area, radius);
                Canvas::new(&mut whole, 40, 30).shape(area, 0xFFFFFF, |x, y| {
                    let d = edge(x, y);
                    d.max(-d - thick)
                });
                assert!(quick == whole, "{w} x {h}, {radius}, {thick}");
            }
        }
    }

    #[test]
    fn blend_goes_from_one_color_to_the_other() {
        assert_eq!(blend(0xFF10_2030, 0xA0B0C0, 0), 0xFF10_2030);
        assert_eq!(blend(0xFF10_2030, 0xA0B0C0, 255), 0xFFA0_B0C0);
        assert_eq!(blend(0xFF00_0000, 0xFFFFFF, 128), 0xFF80_8080);
    }

    #[test]
    fn shape_covers_the_area_it_has() {
        let mut dots = vec![0xFF00_0000u32; 20 * 20];
        let corners = [(2.0, 2.0), (10.5, 2.0), (10.5, 9.0), (2.0, 9.0)];
        let lines: Vec<_> = (0..4)
            .map(|at| [corners[at], corners[(at + 1) % 4]])
            .collect();
        Canvas::new(&mut dots, 20, 20).figure(&lines, 0xFFFFFF);
        let sum: f32 = dots.iter().map(|dot| (dot & 0xFF) as f32 / 255.0).sum();
        assert!((sum - 8.5 * 7.0).abs() < 0.2, "{sum}");
        assert_eq!(dots[5 * 20 + 5], 0xFFFF_FFFF);
        assert_eq!(dots[5 * 20 + 11], 0xFF00_0000);
    }

    #[test]
    fn cut_corner_is_transparent() {
        let mut dots = vec![0u32; 30 * 20];
        let mut canvas = Canvas::new(&mut dots, 30, 20);
        let all = canvas.clip;
        canvas.fill(all, 0x808080);
        canvas.cut(all, 6.0, true);
        for corner in [0, 29, 19 * 30, 19 * 30 + 29] {
            assert_eq!(dots[corner], 0);
        }
        assert_eq!(dots[10 * 30], 0xFF80_8080);
        assert_eq!(dots[15], 0xFF80_8080);
    }
}
