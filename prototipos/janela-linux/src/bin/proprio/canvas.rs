//! O desenho, ponto a ponto, na memória que o gerenciador de janelas mostra.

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

    fn meet(&self, other: &Self) -> Self {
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

/// Mistura `over` em `under`, com o peso de 0 a 255.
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

    /// Pinta os pontos de `area` pela distância até a borda da figura, negativa do lado de dentro. É o que deixa os cantos e as linhas inclinadas sem serrilhado.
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
        // Só os cantos precisam da conta.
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
        self.shape(area, color, |x, y| {
            let d = edge(x, y);
            d.max(-d - thick)
        });
    }

    /// Uma linha com as pontas redondas.
    pub fn line(&mut self, from: (f32, f32), to: (f32, f32), thick: f32, color: u32) {
        let (left, right) = (from.0.min(to.0) - thick, from.0.max(to.0) + thick);
        let (top, bottom) = (from.1.min(to.1) - thick, from.1.max(to.1) + thick);
        let area = Area::new(
            left as i32,
            top as i32,
            (right - left) as i32 + 2,
            (bottom - top) as i32 + 2,
        );
        let (dx, dy) = (to.0 - from.0, to.1 - from.1);
        let len = (dx * dx + dy * dy).max(1e-6);
        self.shape(area, color, |x, y| {
            let (px, py) = (x - from.0, y - from.1);
            let along = ((px * dx + py * dy) / len).clamp(0.0, 1.0);
            (px - dx * along).hypot(py - dy * along) - thick / 2.0
        });
    }

    pub fn ring(&mut self, center: (f32, f32), radius: f32, thick: f32, color: u32) {
        let reach = (radius + thick).ceil() as i32;
        let (x, y) = (center.0 as i32 - reach, center.1 as i32 - reach);
        self.shape(
            Area::new(x, y, reach * 2 + 2, reach * 2 + 2),
            color,
            |x, y| ((x - center.0).hypot(y - center.1) - radius).abs() - thick / 2.0,
        );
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
    fn nada_sai_do_recorte() {
        let mut dots = vec![0u32; 40 * 30];
        let mut canvas = Canvas::new(&mut dots, 40, 30);
        canvas.clip = Area::new(10, 5, 12, 9);
        canvas.fill(Area::new(-50, -50, 500, 500), 0x112233);
        canvas.round(Area::new(-3, 2, 60, 26), 6.0, 0x445566);
        canvas.outline(Area::new(8, 4, 30, 25), 6.0, 1.0, 0xFFFFFF);
        canvas.line((-9.0, -9.0), (70.0, 60.0), 3.0, 0xFF0000);
        canvas.ring((12.0, 6.0), 9.0, 2.0, 0x00FF00);
        let clip = canvas.clip;
        for (at, dot) in dots.iter().enumerate() {
            let (x, y) = (at as f32 % 40.0, (at / 40) as f32);
            assert_eq!(*dot != 0, clip.has(x.floor(), y), "{x} {y}");
        }
    }

    #[test]
    fn mistura_vai_de_uma_cor_a_outra() {
        assert_eq!(blend(0xFF10_2030, 0xA0B0C0, 0), 0xFF10_2030);
        assert_eq!(blend(0xFF10_2030, 0xA0B0C0, 255), 0xFFA0_B0C0);
        assert_eq!(blend(0xFF00_0000, 0xFFFFFF, 128), 0xFF80_8080);
    }
}
