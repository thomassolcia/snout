//! MP4, M4A and MOV, which are boxes one inside another. HEIC and AVIF photos use the same boxes.

use super::*;
use std::ops::Range;

type Name = [u8; 4];

/// The boxes in this stretch, with the name and where the contents of each are.
fn inside<F: Read + Seek>(from: &mut Source<F>, place: Range<u64>) -> Vec<(Name, Range<u64>)> {
    let (mut out, mut at) = (Vec::new(), place.start);
    while at < place.end && out.len() < PARTS {
        let head = from.some(at, 16);
        let (Some(len), Some(name)) = (be32(&head, 0), head.get(4..8)) else {
            break;
        };
        let (skip, len) = match len {
            0 => (8, place.end - at),
            1 => (16, be64(&head, 8).unwrap_or(0)),
            len => (8, len.into()),
        };
        let end = at.saturating_add(len);
        if len < skip || end > place.end {
            break;
        }
        out.push((name.try_into().unwrap_or_default(), at + skip..end));
        at = end;
    }
    out
}

/// What is in one of these, following the path to it.
fn find<F: Read + Seek>(
    from: &mut Source<F>,
    mut place: Range<u64>,
    path: &[&Name],
) -> Option<Range<u64>> {
    for name in path {
        let all = inside(from, place);
        place = all.into_iter().find(|one| one.0 == **name)?.1;
    }
    Some(place)
}

fn body<F: Read + Seek>(from: &mut Source<F>, place: &Range<u64>) -> Vec<u8> {
    let len = usize::try_from(place.end - place.start).unwrap_or(MOST);
    from.some(place.start, len)
}

/// How many time units there are in a second, and how many it lasts.
fn clock(raw: &[u8]) -> Option<(f64, f64)> {
    let (scale, length) = if *raw.first()? == 1 {
        (be32(raw, 20)?, be64(raw, 24)? as f64)
    } else {
        (be32(raw, 12)?, be32(raw, 16)?.into())
    };
    (scale > 0).then(|| (scale.into(), length))
}

pub fn read<F: Read + Seek>(from: &mut Source<F>, tags: &mut Tags) -> Option<()> {
    let (mut data, mut is_known) = (0, false);
    for (name, place) in inside(from, 0..from.len) {
        match &name {
            b"moov" => is_known |= movie(from, place, tags).is_some(),
            b"meta" => is_known |= picture(from, place, tags).is_some(),
            b"mdat" => data += place.end - place.start,
            _ => {}
        }
    }
    let field = if tags.get(names::VIDEO_WIDTH).is_some() {
        names::VIDEO_BITRATE
    } else {
        names::AUDIO_BITRATE
    };
    tags.rate_from(field, data);
    is_known.then_some(())
}

fn movie<F: Read + Seek>(from: &mut Source<F>, place: Range<u64>, tags: &mut Tags) -> Option<()> {
    for (name, place) in inside(from, place) {
        match &name {
            b"mvhd" => {
                let (scale, length) = clock(&body(from, &place))?;
                tags.seconds(length / scale);
            }
            b"trak" => _ = track(from, place, tags),
            b"udta" => {
                if let Some(meta) = find(from, place, &[b"meta"]) {
                    // In Apple's there is a number before the boxes, and in QuickTime's there is not.
                    let skip = if from.some(meta.start + 4, 4) == b"hdlr" {
                        0
                    } else {
                        4
                    };
                    let meta = (meta.start + skip).min(meta.end)..meta.end;
                    if let Some(list) = find(from, meta, &[b"ilst"]) {
                        words(from, list, tags);
                    }
                }
            }
            _ => {}
        }
    }
    tags.get(names::DURATION).map(drop)
}

fn track<F: Read + Seek>(from: &mut Source<F>, place: Range<u64>, tags: &mut Tags) -> Option<()> {
    let media = find(from, place, &[b"mdia"])?;
    let kind = find(from, media.clone(), &[b"hdlr"])?;
    let kind = from.all(kind.start + 8, 4)?;
    let time = find(from, media.clone(), &[b"mdhd"])?;
    let (scale, length) = clock(&body(from, &time))?;
    let table = find(from, media, &[b"minf", b"stbl"])?;
    let about = find(from, table.clone(), &[b"stsd"])?;
    // After the count comes the description of how the track was recorded.
    let about = from.some(about.start + 8, 64);
    match kind.as_slice() {
        b"vide" => {
            tags.number(names::VIDEO_WIDTH, be16(&about, 32)?);
            tags.number(names::VIDEO_HEIGHT, be16(&about, 34)?);
            let steps = find(from, table, &[b"stts"])?;
            let steps = body(from, &steps);
            let steps = steps.get(8..)?.as_chunks::<8>().0.iter();
            let frames: f64 = steps
                .map(|step| f64::from(be32(step, 0).unwrap_or(0)))
                .sum();
            tags.number(
                names::VIDEO_RATE,
                (frames * scale / length * 1000.0).round(),
            );
        }
        b"soun" => {
            tags.number(names::CHANNELS, be16(&about, 24)?);
            // The sample rate of a very high-resolution sound does not fit in its place.
            let rate = be16(&about, 32).filter(|rate| *rate > 0);
            tags.number(names::SAMPLES, rate.map_or(scale, f64::from));
        }
        _ => {}
    }
    Some(())
}

/// The title, the artist and the rest of what music programs store.
fn words<F: Read + Seek>(from: &mut Source<F>, place: Range<u64>, tags: &mut Tags) {
    for (name, place) in inside(from, place) {
        for (_, place) in inside(from, place).iter().filter(|one| &one.0 == b"data") {
            let raw = body(from, place);
            let Some(raw) = raw.get(8..) else {
                continue;
            };
            let text = || loose(raw);
            match &name {
                b"\xA9nam" => tags.text(names::TITLE, &text()),
                b"\xA9ART" => tags.more(names::ARTIST, &text()),
                b"aART" => tags.more(names::ALBUM_ARTIST, &text()),
                b"\xA9alb" => tags.text(names::ALBUM, &text()),
                b"\xA9gen" => tags.more(names::GENRE, &text()),
                b"\xA9wrt" => tags.more(names::COMPOSER, &text()),
                b"\xA9cmt" => tags.text(names::COMMENT, &text()),
                b"\xA9dir" => tags.more(names::DIRECTOR, &text()),
                b"\xA9day" => tags.year(&text()),
                b"cprt" => tags.text(names::COPYRIGHT, &text()),
                b"trkn" => tags.number(names::TRACK, be16(raw, 2).unwrap_or(0)),
                b"gnre" => {
                    let which = be16(raw, 0).unwrap_or(0).wrapping_sub(1);
                    tags.more(names::GENRE, id3::genre(which.into()).unwrap_or_default());
                }
                _ => {}
            }
        }
    }
}

/// A HEIC or AVIF photo. The big one is made of pieces, each with its own size, and the one that counts is the largest.
fn picture<F: Read + Seek>(from: &mut Source<F>, place: Range<u64>, tags: &mut Tags) -> Option<()> {
    let meta = (place.start + 4).min(place.end)..place.end;
    let about = find(from, meta.clone(), &[b"iprp", b"ipco"])?;
    let (mut best, mut bits) = ((0, 0), 0u32);
    for (name, place) in inside(from, about) {
        let raw = from.some(place.start, 32);
        match &name {
            b"ispe" => {
                let sides = (be32(&raw, 4)?, be32(&raw, 8)?);
                best = best.max_by(sides);
            }
            b"pixi" => {
                let count = usize::from(*raw.get(4)?);
                let each = raw.get(5..5 + count)?.iter();
                bits = bits.max(each.map(|bits| u32::from(*bits)).sum());
            }
            _ => {}
        }
    }
    tags.number(names::IMAGE_WIDTH, best.0);
    tags.number(names::IMAGE_HEIGHT, best.1);
    tags.number(names::IMAGE_BITS, bits);
    if let Some(raw) = camera(from, meta) {
        let skip = (be32(&raw, 0)? as usize).checked_add(4)?;
        exif::read(raw.get(skip..)?, tags);
    }
    tags.get(names::IMAGE_WIDTH).map(drop)
}

trait Sides {
    fn max_by(self, other: Self) -> Self;
}

impl Sides for (u32, u32) {
    fn max_by(self, other: Self) -> Self {
        let area = |(wide, tall): Self| u64::from(wide) * u64::from(tall);
        if area(other) > area(self) {
            other
        } else {
            self
        }
    }
}

/// The EXIF of one of these photos sits loose in the file, and a table says where.
fn camera<F: Read + Seek>(from: &mut Source<F>, meta: Range<u64>) -> Option<Vec<u8>> {
    let list = find(from, meta.clone(), &[b"iinf"])?;
    let skip = if from.some(list.start, 1).first()? == &0 {
        6
    } else {
        8
    };
    let mut wanted = None;
    for (_, place) in inside(from, (list.start + skip).min(list.end)..list.end) {
        let raw = from.some(place.start, 16);
        let (id, kind) = match raw.first()? {
            2 => (be16(&raw, 4)?.into(), raw.get(8..12)?),
            3 => (be32(&raw, 4)?, raw.get(10..14)?),
            _ => continue,
        };
        if kind == b"Exif" {
            wanted = Some(id);
        }
    }
    let wanted = wanted?;
    let place = find(from, meta, &[b"iloc"])?;
    let raw = body(from, &place);
    let version = *raw.first()?;
    let sizes = [
        raw.get(4)? >> 4,
        raw.get(4)? & 15,
        raw.get(5)? >> 4,
        raw.get(5)? & 15,
    ];
    let [offset, length, base, index] = sizes.map(usize::from);
    let mut at = 6;
    let mut number = |size: usize| {
        let part = raw.get(at..at + size)?;
        at += size;
        Some(
            part.iter()
                .fold(0u64, |sum, byte| sum << 8 | u64::from(*byte)),
        )
    };
    let wide = if version < 2 { 2 } else { 4 };
    let count = number(wide)?;
    for _ in 0..count.min(PARTS as u64) {
        let id = number(wide)?;
        let how = if version > 0 { number(2)? } else { 0 };
        number(2)?;
        let base = number(base)?;
        let extents = number(2)?;
        for _ in 0..extents {
            if version > 0 {
                number(index)?;
            }
            let (offset, length) = (number(offset)?, number(length)?);
            if id == u64::from(wanted) && how == 0 {
                return Some(from.some(base.checked_add(offset)?, length as usize));
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::super::exif::tests::exif;
    use super::super::tests::{number, read_all, text};
    use super::*;

    fn boxed(name: &[u8; 4], parts: &[&[u8]]) -> Vec<u8> {
        let body = parts.concat();
        [&(body.len() as u32 + 8).to_be_bytes()[..], name, &body].concat()
    }

    fn time(scale: u32, length: u32) -> Vec<u8> {
        let mut raw = vec![0; 12];
        raw.extend(scale.to_be_bytes());
        raw.extend(length.to_be_bytes());
        raw
    }

    fn part(kind: &[u8; 4], scale: u32, length: u32, about: &[u8], steps: &[u8]) -> Vec<u8> {
        let hdlr = boxed(b"hdlr", &[&[0; 8], kind]);
        let stsd = boxed(b"stsd", &[&[0, 0, 0, 0, 0, 0, 0, 1], about]);
        let stts = boxed(b"stts", &[&[0, 0, 0, 0, 0, 0, 0, 1], steps]);
        let minf = boxed(b"minf", &[&boxed(b"stbl", &[&stsd, &stts])]);
        let mdhd = boxed(b"mdhd", &[&time(scale, length)]);
        boxed(b"trak", &[&boxed(b"mdia", &[&mdhd, &hdlr, &minf])])
    }

    #[test]
    fn video_says_size_duration_and_title() {
        let mut wide = vec![0; 64];
        wide[32..36].copy_from_slice(&[7, 128, 4, 56]);
        let mut sound = vec![0; 64];
        sound[25] = 2;
        sound[32..34].copy_from_slice(&48_000u16.to_be_bytes());
        let video = part(
            b"vide",
            30_000,
            300_300,
            &wide,
            &[0, 0, 1, 44, 0, 0, 3, 233],
        );
        let audio = part(b"soun", 48_000, 480_480, &sound, &[]);
        let name = boxed(
            b"\xA9nam",
            &[&boxed(b"data", &[&[0; 8], "Férias".as_bytes()])],
        );
        let meta = boxed(b"meta", &[&[0; 4], &boxed(b"ilst", &[&name])]);
        let mvhd = boxed(b"mvhd", &[&time(1000, 10_010)]);
        let moov = boxed(b"moov", &[&mvhd, &video, &audio, &boxed(b"udta", &[&meta])]);
        let raw = [
            boxed(b"ftyp", &[b"isom"]),
            boxed(b"mdat", &[&[0; 10_010]]),
            moov,
        ]
        .concat();
        let tags = read_all(raw, "mp4");
        assert_eq!(number(&tags, names::VIDEO_WIDTH), 1920.0);
        assert_eq!(number(&tags, names::VIDEO_HEIGHT), 1080.0);
        assert_eq!(number(&tags, names::VIDEO_RATE), 29_970.0);
        assert_eq!(number(&tags, names::DURATION), 10.01 * SECOND);
        assert_eq!(number(&tags, names::VIDEO_BITRATE), 8000.0);
        assert_eq!(number(&tags, names::CHANNELS), 2.0);
        assert_eq!(text(&tags, names::TITLE), "Férias");
    }

    #[test]
    fn phone_photo_says_size_and_camera() {
        let side = |wide: u32, tall: u32| {
            boxed(
                b"ispe",
                &[&[0; 4], &wide.to_be_bytes(), &tall.to_be_bytes()],
            )
        };
        let ipco = boxed(b"ipco", &[&side(512, 512), &side(4032, 3024)]);
        let photo = exif(true, &[(0x0110, 2, 10, b"iPhone 15\0".to_vec())]);
        let photo = [&[0, 0, 0, 6][..], b"Exif\0\0", &photo].concat();
        let infe = boxed(b"infe", &[&[2, 0, 0, 0, 0, 9, 0, 0], b"Exif"]);
        let iinf = boxed(b"iinf", &[&[0, 0, 0, 0, 0, 1], &infe]);
        let build = |at: u32| {
            let place = [
                &[0, 9, 0, 0, 0, 1][..],
                &at.to_be_bytes(),
                &(photo.len() as u32).to_be_bytes(),
            ];
            let iloc = boxed(b"iloc", &[&[0, 0, 0, 0, 0x44, 0, 0, 1], &place.concat()]);
            let iprp = boxed(b"iprp", &[&ipco]);
            [
                boxed(b"ftyp", &[b"heic"]),
                boxed(b"meta", &[&[0; 4], &iinf, &iloc, &iprp]),
            ]
            .concat()
        };
        let start = build(0).len() as u32 + 8;
        let raw = [build(start), boxed(b"mdat", &[&photo])].concat();
        let tags = read_all(raw, "heic");
        assert_eq!(number(&tags, names::IMAGE_WIDTH), 4032.0);
        assert_eq!(text(&tags, names::MODEL), "iPhone 15");
    }
}
