//! The mouse cursor, for a window manager that does not draw it for us. The picture comes from the user's theme, in the files all programs use.

use super::screen::{Cursor, edge};
use super::sheet::Sheet;
use super::wire::{Arg::*, Wire};
use std::os::fd::AsRawFd;
use std::path::PathBuf;

pub struct Image {
    pub size: (i32, i32),
    /// The pixel that clicks.
    pub spot: (i32, i32),
    pub dots: Vec<u32>,
}

/// The small window in which the cursor appears.
#[derive(Default)]
pub struct Pointer {
    pub surface: u32,
    /// The last two pictures: the other side may still be reading the previous one.
    kept: Vec<(u32, Sheet)>,
}

impl Pointer {
    pub fn show(&mut self, wire: &mut Wire, compositor: u32, shm: u32, image: &Image, zoom: i32) {
        if self.surface == 0 {
            self.surface = wire.make(compositor, 0, &[]);
        }
        let (w, h) = image.size;
        let Ok(mut sheet) = Sheet::new(image.dots.len()) else {
            return;
        };
        sheet.dots().copy_from_slice(&image.dots);
        let args = [Fd(sheet.file.as_raw_fd()), I(sheet.len() as i32 * 4)];
        let pool = wire.make(shm, 0, &args);
        let id = wire.make(pool, 0, &[I(0), I(w), I(h), I(w * 4), U(0)]);
        wire.send(pool, 1, &[]);
        // The buffer's file travels with the request, and the buffer can only go after it.
        _ = wire.flush();
        wire.send(self.surface, 8, &[I(zoom)]);
        wire.send(self.surface, 1, &[U(id), I(0), I(0)]);
        wire.send(self.surface, 9, &[I(0), I(0), I(w), I(h)]);
        wire.send(self.surface, 6, &[]);
        self.kept.push((id, sheet));
        if self.kept.len() > 2 {
            wire.send(self.kept.remove(0).0, 0, &[]);
        }
    }

    pub fn leave(&mut self, wire: &mut Wire) {
        for (id, _) in self.kept.drain(..) {
            wire.send(id, 0, &[]);
        }
        if self.surface != 0 {
            wire.send(std::mem::take(&mut self.surface), 0, &[]);
        }
    }
}

fn names(cursor: Cursor) -> [&'static str; 2] {
    match cursor {
        Cursor::Arrow => ["default", "left_ptr"],
        Cursor::Text => ["text", "xterm"],
        Cursor::Hand => ["pointer", "hand2"],
        Cursor::Column => ["col-resize", "sb_h_double_arrow"],
        Cursor::Edge(edges) => match edges {
            edge::TOP => ["n-resize", "top_side"],
            edge::BELOW => ["s-resize", "bottom_side"],
            edge::LEFT => ["w-resize", "left_side"],
            edge::RIGHT => ["e-resize", "right_side"],
            e if e == edge::TOP | edge::LEFT => ["nw-resize", "top_left_corner"],
            e if e == edge::TOP | edge::RIGHT => ["ne-resize", "top_right_corner"],
            e if e == edge::BELOW | edge::LEFT => ["sw-resize", "bottom_left_corner"],
            _ => ["se-resize", "bottom_right_corner"],
        },
    }
}

pub fn load(cursor: Cursor, zoom: i32) -> Option<Image> {
    let side = std::env::var("XCURSOR_SIZE")
        .ok()
        .and_then(|s| s.parse().ok());
    let side = side.unwrap_or(24).clamp(8, 256) * zoom;
    let theme = std::env::var("XCURSOR_THEME").ok();
    let themes = theme
        .iter()
        .map(String::as_str)
        .chain(["default", "Adwaita", "DMZ-White"]);
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_default();
    let folders = [
        home.join(".local/share/icons"),
        home.join(".icons"),
        "/usr/share/icons".into(),
        "/usr/share/pixmaps".into(),
    ];
    for theme in themes {
        for folder in &folders {
            for name in names(cursor) {
                let path = folder.join(theme).join("cursors").join(name);
                if let Some(image) = std::fs::read(path).ok().and_then(|raw| read(&raw, side)) {
                    return Some(image);
                }
            }
        }
    }
    None
}

/// A cursor file has the same picture in several sizes. The first of the size closest to `side` is kept.
fn read(raw: &[u8], side: i32) -> Option<Image> {
    const IMAGE: u32 = 0xFFFD_0002;
    let word = |at: usize| {
        let bytes = raw.get(at..at.checked_add(4)?)?;
        Some(u32::from_le_bytes(bytes.try_into().unwrap()))
    };
    if !raw.starts_with(b"Xcur") {
        return None;
    }
    let (head, count) = (word(4)? as usize, word(12)?.min(1000) as usize);
    let mut best: Option<(i32, usize)> = None;
    for at in 0..count {
        let entry = head.checked_add(at * 12)?;
        if word(entry)? == IMAGE {
            let far = (word(entry + 4)? as i32).abs_diff(side) as i32;
            if best.is_none_or(|(near, _)| far < near) {
                best = Some((far, word(entry + 8)? as usize));
            }
        }
    }
    let at = best?.1;
    let number = |place: usize| word(at.checked_add(place)?).map(|n| n as i32);
    let size = (number(16)?, number(20)?);
    let spot = (number(24)?, number(28)?);
    if !(1..=1024).contains(&size.0) || !(1..=1024).contains(&size.1) {
        return None;
    }
    let start = at.checked_add(36)?;
    let body = raw.get(start..start.checked_add((size.0 * size.1) as usize * 4)?)?;
    let dots = body
        .as_chunks::<4>()
        .0
        .iter()
        .map(|dot| u32::from_le_bytes(*dot));
    Some(Image {
        size,
        spot,
        dots: dots.collect(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(sizes: &[i32]) -> Vec<u8> {
        let mut words = vec![16, 1, sizes.len() as u32];
        let mut at = 16 + sizes.len() as u32 * 12;
        for size in sizes {
            words.extend([0xFFFD_0002, *size as u32, at]);
            at += 36 + (size * size) as u32 * 4;
        }
        for size in sizes {
            let side = *size as u32;
            words.extend([36, 0xFFFD_0002, side, 1, side, side, 3, 4, 50]);
            words.extend(std::iter::repeat_n(side, (side * side) as usize));
        }
        let mut raw = b"Xcur".to_vec();
        raw.extend(words.iter().flat_map(|word| word.to_le_bytes()));
        raw
    }

    #[test]
    fn cursor_comes_in_the_closest_size() {
        let raw = file(&[24, 32, 48]);
        for (wanted, got) in [(24, 24), (30, 32), (96, 48), (8, 24)] {
            let image = read(&raw, wanted).unwrap();
            assert_eq!((image.size, image.spot), ((got, got), (3, 4)));
            assert_eq!(image.dots, vec![got as u32; (got * got) as usize]);
        }
    }

    #[test]
    fn broken_file_does_not_crash() {
        let raw = file(&[4, 6]);
        for cut in 0..raw.len() {
            _ = read(&raw[..cut], 6);
        }
        for at in 4..60 {
            let mut bad = raw.clone();
            bad[at] = 0xFF;
            _ = read(&bad, 6);
        }
        assert!(read(b"outra coisa", 24).is_none());
    }
}
