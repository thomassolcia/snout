//! FLAC and Ogg, with Vorbis, Opus and Theora inside.

use super::*;

/// The list of texts both formats use, `NOME=valor`.
fn comments(raw: &[u8], tags: &mut Tags) -> Option<()> {
    let mut at = 4 + le32(raw, 0)? as usize;
    let count = le32(raw, at)?;
    at += 4;
    let mut about = String::new();
    for _ in 0..count.min(PARTS as u32) {
        let len = le32(raw, at)? as usize;
        let end = (at + 4).checked_add(len)?;
        let line = loose(raw.get(at + 4..end)?);
        at = end;
        let Some((name, text)) = line.split_once('=') else {
            continue;
        };
        match name.to_ascii_uppercase().as_str() {
            "TITLE" => tags.text(names::TITLE, text),
            "ARTIST" => tags.more(names::ARTIST, text),
            "ALBUMARTIST" | "ALBUM ARTIST" => tags.more(names::ALBUM_ARTIST, text),
            "ALBUM" => tags.text(names::ALBUM, text),
            "COMPOSER" => tags.more(names::COMPOSER, text),
            "GENRE" => tags.more(names::GENRE, text),
            "DIRECTOR" => tags.more(names::DIRECTOR, text),
            "COPYRIGHT" => tags.text(names::COPYRIGHT, text),
            "COMMENT" => tags.text(names::COMMENT, text),
            "DESCRIPTION" => about = text.to_owned(),
            "DATE" | "YEAR" => tags.year(text),
            "TRACKNUMBER" => tags.track(text),
            _ => {}
        }
    }
    // Hardly anyone writes both. When both are there, what the user wrote is the comment.
    tags.text(names::COMMENT, &about);
    Some(())
}

pub fn flac<F: Read + Seek>(from: &mut Source<F>, start: u64, tags: &mut Tags) -> Option<()> {
    let mut at = start + 4;
    for _ in 0..PARTS {
        let head = from.all(at, 4)?;
        let len = u64::from(be32(&head, 0)? & 0xFF_FFFF);
        match head[0] & 0x7F {
            0 => about(&from.all(at + 4, 34)?, tags)?,
            4 => _ = comments(&from.some(at + 4, len as usize), tags),
            _ => {}
        }
        at += 4 + len;
        if head[0] & 0x80 != 0 {
            break;
        }
    }
    tags.rate_from(names::AUDIO_BITRATE, from.len.saturating_sub(at));
    tags.get(names::SAMPLES).map(drop)
}

fn about(raw: &[u8], tags: &mut Tags) -> Option<()> {
    let packed = be64(raw, 10)?;
    let rate = (packed >> 44) as u32;
    tags.number(names::SAMPLES, rate);
    tags.number(names::CHANNELS, (packed >> 41 & 7) as u32 + 1);
    tags.seconds((packed & 0xF_FFFF_FFFF) as f64 / f64::from(rate));
    Some(())
}

/// One of the streams of an Ogg.
struct Stream {
    serial: u32,
    /// What has already come from the first packets, and where each one ends.
    raw: Vec<u8>,
    ends: Vec<usize>,
}

pub fn ogg<F: Read + Seek>(from: &mut Source<F>, tags: &mut Tags) -> Option<()> {
    let mut streams: Vec<Stream> = Vec::new();
    let mut at = 0;
    // The first packet of each stream says what it is, and the second brings the texts.
    for _ in 0..PARTS {
        let head = from.some(at, 27 + 255);
        if !head.starts_with(b"OggS") {
            break;
        }
        let (serial, count) = (le32(&head, 14)?, usize::from(*head.get(26)?));
        let table = head.get(27..27 + count)?;
        let len: usize = table.iter().map(|part| usize::from(*part)).sum();
        let is_first = head.get(5)? & 2 != 0;
        if is_first && streams.len() < 16 {
            streams.push(Stream {
                serial,
                raw: Vec::new(),
                ends: Vec::new(),
            });
        }
        let stream = streams.iter_mut().find(|stream| stream.serial == serial);
        if let Some(stream) = stream.filter(|s| s.ends.len() < 2 && s.raw.len() < MOST) {
            let mut end = stream.raw.len();
            stream.raw.extend(from.some(at + 27 + count as u64, len));
            for part in table {
                end += usize::from(*part);
                if *part < 255 {
                    stream.ends.push(end);
                }
            }
        }
        if !is_first && streams.iter().all(|stream| stream.ends.len() > 1) {
            break;
        }
        at += 27 + count as u64 + len as u64;
    }
    let tail_at = from.len.saturating_sub(128 << 10);
    let tail = from.some(tail_at, 128 << 10);
    let mut is_known = false;
    for stream in &streams {
        let first = stream.raw.get(..*stream.ends.first()?)?;
        let second = stream
            .ends
            .get(1)
            .and_then(|end| stream.raw.get(first.len()..*end));
        let second = second.unwrap_or_default();
        // How many samples had already gone by at the last piece of this stream.
        let last = || {
            let mut rest = &tail[..];
            while let Some(at) = memchr::memmem::rfind(rest, b"OggS") {
                let page = &rest[at..];
                let count = page.get(6..14)?.try_into().ok().map(u64::from_le_bytes);
                if le32(page, 14)? == stream.serial && count != Some(u64::MAX) {
                    return count;
                }
                rest = &rest[..at];
            }
            None
        };
        if let Some(raw) = first.strip_prefix(b"\x01vorbis") {
            let rate = le32(raw, 5)?;
            tags.number(names::CHANNELS, *raw.get(4)?);
            tags.number(names::SAMPLES, rate);
            tags.number(names::AUDIO_BITRATE, le32(raw, 13)? as i32);
            tags.seconds(last().unwrap_or(0) as f64 / f64::from(rate));
            comments(second.strip_prefix(b"\x03vorbis").unwrap_or_default(), tags);
            is_known = true;
        } else if let Some(raw) = first.strip_prefix(b"OpusHead") {
            let skip = u64::from(le16(raw, 2)?);
            tags.number(names::CHANNELS, *raw.get(1)?);
            // Whatever the rate of the earlier sound, Opus's is always this one.
            tags.number(names::SAMPLES, 48_000);
            tags.seconds(last().unwrap_or(0).saturating_sub(skip) as f64 / 48_000.0);
            comments(second.strip_prefix(b"OpusTags").unwrap_or_default(), tags);
            is_known = true;
        } else if first.starts_with(b"\x80theora") {
            let three = |at| be32(&[&[0], first.get(at..at + 3)?].concat(), 0);
            tags.number(names::VIDEO_WIDTH, three(14)?);
            tags.number(names::VIDEO_HEIGHT, three(17)?);
            let rate = f64::from(be32(first, 22)?) / f64::from(be32(first, 26)?);
            tags.number(names::VIDEO_RATE, (rate * 1000.0).round());
            let shift = be16(first, 40)? >> 5 & 31;
            let last = last().unwrap_or(0);
            let frames = (last >> shift) + (last & ((1 << shift) - 1));
            tags.seconds(frames as f64 / rate);
            comments(second.strip_prefix(b"\x81theora").unwrap_or_default(), tags);
            is_known = true;
        } else if first.starts_with(b"\x7FFLAC") {
            about(first.get(17..)?, tags)?;
            comments(second.get(4..).unwrap_or_default(), tags);
            is_known = true;
        }
    }
    let field = if tags.get(names::VIDEO_WIDTH).is_some() {
        names::VIDEO_BITRATE
    } else {
        names::AUDIO_BITRATE
    };
    tags.rate_from(field, from.len);
    is_known.then_some(())
}

#[cfg(test)]
mod tests {
    use super::super::tests::{number, read_all, text};
    use super::*;

    fn list(lines: &[&str]) -> Vec<u8> {
        let long = |n: usize| (n as u32).to_le_bytes();
        let mut raw = [&long(5)[..], b"teste", &long(lines.len())].concat();
        for line in lines {
            raw.extend(long(line.len()));
            raw.extend(line.as_bytes());
        }
        raw
    }

    #[test]
    fn flac_says_duration_and_artists() {
        let words = list(&[
            "TITLE=Construção",
            "artist=Chico",
            "ARTIST=Outro",
            "DATE=1971-01-01",
            "DESCRIPTION=da caixa",
            "COMMENT=gostei",
        ]);
        let mut about = vec![0; 34];
        let packed = 44_100u64 << 44 | 1 << 41 | 15 << 36 | 441_000;
        about[10..18].copy_from_slice(&packed.to_be_bytes());
        let mut raw = b"fLaC\0\0\0\x22".to_vec();
        raw.extend(about);
        raw.push(0x84);
        raw.extend(&(words.len() as u32).to_be_bytes()[1..]);
        raw.extend(words);
        raw.extend(vec![0; 12_500]);
        let tags = read_all(raw, "flac");
        assert_eq!(text(&tags, names::TITLE), "Construção");
        assert_eq!(text(&tags, names::ARTIST), "Chico; Outro");
        assert_eq!(text(&tags, names::AUTHOR), "Chico; Outro");
        assert_eq!(number(&tags, names::DURATION), 10.0 * SECOND);
        assert_eq!(number(&tags, names::CHANNELS), 2.0);
        assert_eq!(number(&tags, names::YEAR), 1971.0);
        assert_eq!(text(&tags, names::COMMENT), "gostei");
        assert_eq!(number(&tags, names::AUDIO_BITRATE), 10_000.0);
    }

    fn page(kind: u8, count: u64, serial: u32, body: &[u8]) -> Vec<u8> {
        let mut table = vec![255; body.len() / 255];
        table.push((body.len() % 255) as u8);
        let mut raw = [&b"OggS\0"[..], &[kind], &count.to_le_bytes()].concat();
        raw.extend(serial.to_le_bytes());
        raw.extend([0; 8]);
        raw.push(table.len() as u8);
        raw.extend(table);
        raw.extend(body);
        raw
    }

    #[test]
    fn opus_counts_up_to_the_last_piece() {
        let head = b"OpusHead\x01\x02\x38\x01\x80\xBB\0\0\0\0\0";
        let long = "x".repeat(700);
        let words = [
            b"OpusTags".to_vec(),
            list(&["TITLE=Fala", &format!("COMMENT={long}")]),
        ]
        .concat();
        let raw = [
            page(2, 0, 7, head),
            page(0, 0, 7, &words),
            page(0, 48_312, 7, &[1; 300]),
            page(4, 96_312, 7, &[1; 300]),
        ]
        .concat();
        let tags = read_all(raw, "opus");
        assert_eq!(text(&tags, names::TITLE), "Fala");
        assert_eq!(text(&tags, names::COMMENT), long);
        assert_eq!(number(&tags, names::DURATION), 2.0 * SECOND);
    }
}
