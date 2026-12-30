//! The dates the disk keeps for each item: reads and changes them. The creation one is left out, because on Linux no program can change it.

use super::actions::path_of;
use super::line;
use snout::build::EPOCH;
use snout::calendar::{Habits, clock_of, read_clock, ticks_of};
use snout::protocol::Row;
use std::ffi::CString;
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::MetadataExt;

/// When it was modified and when it was last opened, in seconds since 1970.
pub type Dates = [Option<i64>; 2];

/// Both as the user would write them.
pub fn read(row: &Row) -> io::Result<[String; 2]> {
    let now = std::fs::symlink_metadata(path_of(row))?;
    Ok([now.mtime(), now.atime()].map(shown))
}

pub fn shown(seconds: i64) -> String {
    let ticks = u64::try_from(seconds)
        .ok()
        .map(|s| (s + EPOCH) * 10_000_000);
    ticks
        .and_then(clock_of)
        .map_or_else(String::new, line::exact)
}

/// The dates that change, or the first field that could not be understood. What was left blank or as it was does not change.
pub fn wanted(now: [&str; 2], before: &[String; 2]) -> Result<Dates, usize> {
    let mut out = [None; 2];
    for (at, (now, before)) in now.iter().zip(before).enumerate() {
        let now = now.trim();
        if now.is_empty() || now == before {
            continue;
        }
        let ticks = read_clock(now, Habits::current()).and_then(ticks_of);
        let seconds = ticks.map(|ticks| (ticks / 10_000_000) as i64 - EPOCH as i64);
        out[at] = Some(seconds.ok_or(at)?);
    }
    Ok(out)
}

/// On a symbolic link the one changed is the link, not what it points to.
fn write(row: &Row, dates: Dates) -> io::Result<()> {
    let path = CString::new(path_of(row).as_os_str().as_bytes())?;
    let [modified, accessed] = dates.map(|date| libc::timespec {
        tv_sec: date.unwrap_or(0),
        tv_nsec: if date.is_some() { 0 } else { libc::UTIME_OMIT },
    });
    let times = [accessed, modified];
    // SAFETY: the path is zero-terminated, and these are the two dates the call expects.
    let done = unsafe {
        let how = libc::AT_SYMLINK_NOFOLLOW;
        libc::utimensat(libc::AT_FDCWD, path.as_ptr(), times.as_ptr(), how)
    };
    if done == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

/// What did not change: the first one, how many there were and its reason.
#[derive(Debug, PartialEq)]
pub struct Missed {
    pub name: String,
    pub count: usize,
    pub error: i32,
}

/// How many changed and, if any did not, which.
pub fn write_all(rows: &[Row], dates: Dates) -> (usize, Option<Missed>) {
    let mut missed: Option<Missed> = None;
    let mut done = 0;
    for row in rows {
        match (write(row, dates), &mut missed) {
            (Ok(()), _) => done += 1,
            (Err(_), Some(missed)) => missed.count += 1,
            (Err(error), none) => {
                *none = Some(Missed {
                    name: line::shown(&row.name),
                    count: 1,
                    error: super::trash::number(&error),
                });
            }
        }
    }
    (done, missed)
}

#[cfg(test)]
mod tests {
    use super::super::trash::tests::{Room, row};
    use super::*;

    #[test]
    fn only_the_requested_dates_change() {
        let room = Room::new("datas");
        let path = room.put("ação.txt", "nada");
        let link = room.0.join("atalho");
        std::os::unix::fs::symlink(&path, &link).unwrap();
        let of = |path| {
            let now = std::fs::symlink_metadata(path).unwrap();
            [now.mtime(), now.atime()]
        };
        let [before, linked] = [of(&path), of(&link)];
        assert_eq!(write_all(&[row(&path)], [Some(1_700_000_000), None]).0, 1);
        assert_eq!(of(&path), [1_700_000_000, before[1]]);
        write(&row(&path), [None, Some(1_600_000_000)]).unwrap();
        assert_eq!(of(&path), [1_700_000_000, 1_600_000_000]);
        assert_eq!(of(&link), linked);
        write(&row(&link), [Some(1_500_000_000), None]).unwrap();
        assert_eq!((of(&link)[0], of(&path)[0]), (1_500_000_000, 1_700_000_000));
        // A folder also has its own, and one that does not exist is counted.
        let rows = [
            row(&room.0),
            row(&room.0.join("nada")),
            row(&room.0.join("x")),
        ];
        let (done, missed) = write_all(&rows, [Some(1_400_000_000), None]);
        assert_eq!((done, of(&room.0)[0]), (1, 1_400_000_000));
        let wanted = Missed {
            name: "nada".to_owned(),
            count: 2,
            error: libc::ENOENT,
        };
        assert_eq!(missed, Some(wanted));
    }

    #[test]
    fn what_is_typed_becomes_a_date_and_comes_back_the_same() {
        let before = [shown(1_700_000_000), shown(1_600_000_000)];
        assert!(before[0].ends_with(":20"), "{}", before[0]);
        let same = [before[0].as_str(), before[1].as_str()];
        assert_eq!(wanted(same, &before), Ok([None, None]));
        assert_eq!(wanted(["", "  "], &before), Ok([None, None]));
        let empty = [String::new(), String::new()];
        assert_eq!(
            wanted(same, &empty),
            Ok([Some(1_700_000_000), Some(1_600_000_000)])
        );
        assert_eq!(wanted([&before[1], "ontem"], &before), Err(1));
        assert_eq!(wanted(["31/02/2026", ""], &before), Err(0));
        // Without the time, it is the start of the day, and with the year in front it works in any language.
        let day = wanted(["2026-01-02", ""], &empty).unwrap()[0].unwrap();
        assert!(shown(day).contains("00:00:00"));
    }
}
