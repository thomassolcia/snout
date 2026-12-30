//! O que toda parte da janela usa para desenhar: medidas na ampliação da tela, uma linha de texto, um símbolo e um botão. É o mesmo papel do `Brush` do Windows, em `paint.rs`.

use super::canvas::{Area, Canvas, blend};
use super::letters::{Letters, Style, letter};
use super::popup::px;
use super::signs;
use snout::design::*;
use snout::palette::Palette;
use std::ops::Range;

/// Onde um texto encosta no lugar que ele tem.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Lean {
    #[default]
    Left,
    Middle,
    Right,
}

#[derive(Clone, Copy)]
pub struct Ink {
    /// Uma das frações de `design`.
    pub size: (i32, i32),
    pub style: Style,
    pub color: u32,
    pub lean: Lean,
}

impl Ink {
    pub fn new(size: (i32, i32), color: u32) -> Self {
        Self {
            size,
            style: Style::Plain,
            color,
            lean: Lean::Left,
        }
    }

    pub fn lean(self, lean: Lean) -> Self {
        Self { lean, ..self }
    }
}

/// Como um botão está.
#[derive(Clone, Copy, Debug, Default)]
pub struct Touch {
    pub is_main: bool,
    pub is_over: bool,
    pub is_down: bool,
    pub has_focus: bool,
    /// Ainda não dá para apertar.
    pub is_off: bool,
}

pub struct Brush<'a> {
    pub canvas: Canvas<'a>,
    pub letters: &'a mut Letters,
    pub p: &'a Palette,
    pub zoom: u32,
}

impl Brush<'_> {
    pub fn px(&self, value: i32) -> i32 {
        px(self.zoom, value)
    }

    /// O traço mais fino que ainda aparece.
    pub fn hair(&self) -> i32 {
        self.px(HAIR).max(1)
    }

    pub fn sign(&mut self, area: Area, side: i32, symbol: u16, color: u32) {
        let side = self.px(side);
        signs::sign(&mut self.canvas, area, side, symbol, color);
    }

    pub fn round(&mut self, area: Area, corner: i32, color: u32) {
        let corner = self.px(corner) as f32;
        self.canvas.round(area, corner, color);
    }

    pub fn outline(&mut self, area: Area, corner: i32, thick: i32, color: u32) {
        let (corner, thick) = (self.px(corner) as f32, self.px(thick).max(1) as f32);
        self.canvas.outline(area, corner, thick, color);
    }

    /// Escreve uma linha no meio da altura de `area`, com reticências se ela não couber, e devolve onde ela começou e quanto ocupou.
    pub fn line(&mut self, text: &str, area: Area, ink: Ink) -> (f32, f32) {
        let size = letter(self.zoom, ink.size);
        let room = area.w.max(0) as f32;
        let (run, _) = self.letters.fit_as(text, size, room, ink.style);
        let spare = (room - run.wide()).max(0.0);
        let x = area.x as f32
            + match ink.lean {
                Lean::Left => 0.0,
                Lean::Middle => (spare / 2.0).floor(),
                Lean::Right => spare.floor(),
            };
        let base = self.letters.base(area, size);
        self.letters
            .draw(&mut self.canvas, &run, size, (x, base), |_| ink.color);
        (x, run.wide())
    }

    /// O mesmo, com estes trechos acesos, como na lista. O texto fica sempre na frente do destaque, na cor que se lê sobre ele.
    pub fn marked(&mut self, text: &str, area: Area, ink: Ink, marks: &[Range<usize>]) {
        let size = letter(self.zoom, ink.size);
        let (run, end) = self.letters.fit(text, size, area.w.max(0) as f32);
        let x = match ink.lean {
            Lean::Right => (area.right() as f32 - run.wide()).floor(),
            _ => area.x as f32,
        };
        let base = self.letters.base(area, size);
        let (up, down) = self.letters.heights(size);
        let p = self.p;
        for mark in marks.iter().filter(|mark| mark.start < end) {
            let (from, to) = (x + run.at(mark.start), x + run.at(mark.end.min(end)));
            let back = Area::new(from as i32, base - up, (to - from).ceil() as i32, up + down);
            self.round(back, ROUND_SMALL, p.mark);
        }
        let ink = |at: usize| match marks.iter().any(|mark| mark.contains(&at)) {
            true => p.on_mark,
            false => ink.color,
        };
        self.letters
            .draw(&mut self.canvas, &run, size, (x, base), ink);
    }

    /// A moldura de um campo, com o traço embaixo quando é ele que recebe as teclas.
    pub fn field(&mut self, area: Area, has_focus: bool) {
        let p = self.p;
        self.round(area, ROUND, p.field);
        self.outline(area, ROUND, HAIR, p.line);
        if has_focus {
            // O traço acompanha os cantos do campo.
            let thick = self.px(THICK);
            let line = Area::new(area.x, area.below() - thick, area.w, thick);
            let clip = std::mem::replace(&mut self.canvas.clip, line);
            self.round(area, ROUND, p.accent);
            self.canvas.clip = clip;
        }
    }

    pub fn button(&mut self, label: &str, area: Area, touch: Touch) {
        let p = self.p;
        if touch.is_off {
            self.outline(area, ROUND, HAIR, p.line);
            let ink = Ink::new(SCREEN_TEXT, p.off).lean(Lean::Middle);
            self.line(label, area.inset(self.px(TIGHT)), ink);
            return;
        }
        let ink = if touch.is_main { p.on_button } else { p.text };
        if touch.is_main {
            let back = match touch {
                Touch { is_down: true, .. } => p.pressed,
                Touch { is_over: true, .. } => blend(p.button, p.pressed, 127) & 0xFF_FFFF,
                _ => p.button,
            };
            self.round(area, ROUND, back);
            if touch.has_focus {
                // Âmbar sobre âmbar não se vê, e o contorno vai por dentro.
                let inside = area.inset(self.px(THICK));
                self.outline(inside, ROUND_SMALL, HAIR, p.on_button);
            }
        } else {
            let back = match touch {
                Touch { is_down: true, .. } => p.chosen,
                Touch { is_over: true, .. } => p.hover,
                _ => p.back,
            };
            self.round(area, ROUND, back);
            if touch.has_focus {
                self.outline(area, ROUND, THICK, p.accent);
            } else {
                self.outline(area, ROUND, HAIR, p.line);
            }
        }
        let ink = Ink::new(SCREEN_TEXT, ink).lean(Lean::Middle);
        self.line(label, area.inset(self.px(TIGHT)), ink);
    }
}
