//! MKV and WebM.

use super::*;

const SEGMENT: u32 = 0x1853_8067;
const PLACES: u32 = 0x114D_9B74;
const ABOUT: u32 = 0x1549_A966;
const TRACKS: u32 = 0x1654_AE6B;
const WORDS: u32 = 0x1254_C367;
const CLUSTER: u32 = 0x1F43_B675;

/// The name of an element, the size of what is in it and how much the two take up. One that was still being recorded does not say the size.
fn head(raw: &[u8]) -> Option<(u32, Option<u64>, usize)> {
    let size = raw.first()?.leading_zeros() as usize + 1;
    if size > 4 {
        return None;
    }
    let name = raw
        .get(..size)?
        .iter()
        .fold(0, |sum, byte| sum << 8 | u32::from(*byte));
    let first = *raw.get(size)?;
    let wide = first.leading_zeros() as usize + 1;
    if wide > 8 {
        return None;
    }
    let most = (1u64 << (7 * wide)) - 1;
    let start = u64::from(first) & ((1 << (8 - wide)) - 1);
    let rest = raw.get(size + 1..size + wide)?.iter();
    let len = rest.fold(start, |sum, byte| sum << 8 | u64::from(*byte));
    Some((name, (len != most).then_some(len), size + wide))
}

/// Each element in this stretch.
fn each<'a>(mut raw: &'a [u8], mut see: impl FnMut(u32, &'a [u8])) {
    while let Some((name, len, skip)) = head(raw) {
        let len = len.map_or(usize::MAX, |len| len as usize);
        let end = skip.saturating_add(len).min(raw.len());
        see(name, &raw[skip..end]);
        raw = &raw[end..];
    }
}

fn whole(raw: &[u8]) -> u64 {
    raw.iter()
        .take(8)
        .fold(0, |sum, byte| sum << 8 | u64::from(*byte))
}

fn float(raw: &[u8]) -> f64 {
    match raw.len() {
        4 => f32::from_bits(whole(raw) as u32).into(),
        8 => f64::from_bits(whole(raw)),
        _ => 0.0,
    }
}

pub fn read<F: Read + Seek>(from: &mut Source<F>, tags: &mut Tags) -> Option<()> {
    let (_, len, skip) = head(&from.some(0, 12))?;
    let start = len? + skip as u64;
    let (name, _, skip) = head(&from.some(start, 12))?;
    if name != SEGMENT {
        return None;
    }
    let base = start + skip as u64;
    let (mut at, mut later) = (base, Vec::new());
    for _ in 0..PARTS {
        let Some((name, Some(len), skip)) = head(&from.some(at, 12)) else {
            break;
        };
        if name == CLUSTER {
            break;
        }
        let body = at + skip as u64;
        if [PLACES, ABOUT, TRACKS, WORDS].contains(&name) {
            let raw = from.some(body, len as usize);
            if name == PLACES {
                places(&raw, &mut later);
            } else {
                part(name, &raw, tags);
                later.retain(|(known, _)| *known != name);
            }
        }
        at = body.checked_add(len)?;
    }
    // What was left for after the video, which may be gigabytes.
    for (name, place) in later {
        let at = base.checked_add(place)?;
        if let Some((found, Some(len), skip)) = head(&from.some(at, 12))
            && found == name
        {
            part(name, &from.some(at + skip as u64, len as usize), tags);
        }
    }
    let field = if tags.get(names::VIDEO_WIDTH).is_some() {
        names::VIDEO_BITRATE
    } else {
        names::AUDIO_BITRATE
    };
    tags.rate_from(field, from.len);
    Some(())
}

fn places(raw: &[u8], later: &mut Vec<(u32, u64)>) {
    each(raw, |name, raw| {
        if name != 0x4DBB || later.len() > 20 {
            return;
        }
        let (mut which, mut place) = (0, 0);
        each(raw, |name, raw| match name {
            0x53AB => which = whole(raw) as u32,
            0x53AC => place = whole(raw),
            _ => {}
        });
        if [ABOUT, TRACKS, WORDS].contains(&which) {
            later.push((which, place));
        }
    });
}

fn part(name: u32, raw: &[u8], tags: &mut Tags) {
    match name {
        ABOUT => {
            let (mut scale, mut length) = (1e6, 0.0);
            each(raw, |name, raw| match name {
                0x2A_D7B1 => scale = whole(raw) as f64,
                0x4489 => length = float(raw),
                0x7BA9 => tags.text(names::TITLE, &loose(raw)),
                _ => {}
            });
            tags.seconds(length * scale / 1e9);
        }
        TRACKS => each(raw, |name, raw| {
            if name == 0xAE {
                track(raw, tags);
            }
        }),
        _ => each(raw, |name, raw| {
            if name == 0x7373 {
                each(raw, |name, raw| {
                    if name == 0x67C8 {
                        word(raw, tags);
                    }
                });
            }
        }),
    }
}

fn track(raw: &[u8], tags: &mut Tags) {
    let (mut kind, mut step) = (0, 0);
    each(raw, |name, raw| match name {
        0x83 => kind = whole(raw),
        0x23_E383 => step = whole(raw),
        0xE0 => each(raw, |name, raw| match name {
            0xB0 => tags.number(names::VIDEO_WIDTH, whole(raw) as f64),
            0xBA => tags.number(names::VIDEO_HEIGHT, whole(raw) as f64),
            _ => {}
        }),
        0xE1 => each(raw, |name, raw| match name {
            0xB5 => tags.number(names::SAMPLES, float(raw)),
            0x9F => tags.number(names::CHANNELS, whole(raw) as f64),
            _ => {}
        }),
        _ => {}
    });
    // Sound also says how long each of its pieces lasts, and then they are not frames.
    if kind == 1 && step > 0 {
        tags.number(names::VIDEO_RATE, (1e12 / step as f64).round());
    }
}

fn word(raw: &[u8], tags: &mut Tags) {
    let (mut name, mut text) = (String::new(), String::new());
    each(raw, |which, raw| match which {
        0x45A3 => name = loose(raw).to_ascii_uppercase(),
        0x4487 => text = loose(raw),
        _ => {}
    });
    match name.as_str() {
        "TITLE" => tags.text(names::TITLE, &text),
        "ARTIST" => tags.more(names::ARTIST, &text),
        "ALBUM" => tags.text(names::ALBUM, &text),
        "COMPOSER" => tags.more(names::COMPOSER, &text),
        "DIRECTOR" => tags.more(names::DIRECTOR, &text),
        "GENRE" => tags.more(names::GENRE, &text),
        "COMMENT" | "DESCRIPTION" => tags.text(names::COMMENT, &text),
        "COPYRIGHT" => tags.text(names::COPYRIGHT, &text),
        "DATE_RELEASED" | "DATE" => tags.year(&text),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{number, read_all, text};
    use super::*;

    fn put(name: u32, body: &[u8]) -> Vec<u8> {
        let name = name.to_be_bytes();
        let start = name.iter().position(|byte| *byte != 0).unwrap();
        let len = (1u64 << 56 | body.len() as u64).to_be_bytes();
        [&name[start..], &len, body].concat()
    }

    #[test]
    fn mkv_says_size_duration_and_the_texts_at_the_end() {
        let video = [put(0xB0, &[7, 128]), put(0xBA, &[4, 56])].concat();
        let sound = [put(0xB5, &48_000f32.to_be_bytes()), put(0x9F, &[6])].concat();
        let tracks = [
            put(
                0xAE,
                &[
                    put(0x83, &[1]),
                    put(0x23_E383, &40_000_000u32.to_be_bytes()),
                    put(0xE0, &video),
                ]
                .concat(),
            ),
            put(
                0xAE,
                &[
                    put(0x83, &[2]),
                    put(0x23_E383, &32_000_000u32.to_be_bytes()),
                    put(0xE1, &sound),
                ]
                .concat(),
            ),
        ];
        let about = [
            put(0x4489, &90_500f64.to_be_bytes()),
            put(0x7BA9, b"Viagem"),
        ]
        .concat();
        let word = [
            put(0x45A3, b"DIRECTOR"),
            put(0x4487, "Anna Muylaert".as_bytes()),
        ]
        .concat();
        let words = put(WORDS, &put(0x7373, &put(0x67C8, &word)));
        let build = |place: u32| {
            let seek = [
                put(0x53AB, &WORDS.to_be_bytes()),
                put(0x53AC, &place.to_be_bytes()),
            ];
            let head = [
                put(PLACES, &put(0x4DBB, &seek.concat())),
                put(ABOUT, &about),
                put(TRACKS, &tracks.concat()),
                put(CLUSTER, &[0; 500]),
            ];
            head.concat()
        };
        let start = build(0).len() as u32;
        let body = [build(start), words].concat();
        let raw = [put(0x1A45_DFA3, b"\x42\x82\x84webm"), put(SEGMENT, &body)].concat();
        let tags = read_all(raw, "mkv");
        assert_eq!(number(&tags, names::VIDEO_WIDTH), 1920.0);
        assert_eq!(number(&tags, names::VIDEO_RATE), 25_000.0);
        assert_eq!(number(&tags, names::DURATION), 90.5 * SECOND);
        assert_eq!(number(&tags, names::CHANNELS), 6.0);
        assert_eq!(text(&tags, names::TITLE), "Viagem");
        assert_eq!(text(&tags, names::DIRECTOR), "Anna Muylaert");
    }
}
