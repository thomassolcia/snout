//! The dates the disk keeps for each item: reads and changes them.

use crate::actions::with_zero;
use snout::protocol::Row;
use std::fs::{FileTimes, OpenOptions};
use std::io;
use std::os::windows::ffi::OsStringExt;
use std::os::windows::fs::{FileTimesExt, MetadataExt, OpenOptionsExt};
use std::path::PathBuf;
use std::time::{Duration, SystemTime};
use windows_sys::Win32::Storage::FileSystem::{
    FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_WRITE_ATTRIBUTES,
};

/// When it was modified, when it was created and when it was last opened. The disk counts in units of 100 nanoseconds since 1601.
pub type Dates = [Option<u64>; 3];

fn place(row: &Row) -> PathBuf {
    let path = with_zero(&row.path());
    std::ffi::OsString::from_wide(&path[..path.len() - 1]).into()
}

pub fn read(row: &Row) -> io::Result<[u64; 3]> {
    let data = std::fs::symlink_metadata(place(row))?;
    Ok([
        data.last_write_time(),
        data.creation_time(),
        data.last_access_time(),
    ])
}

/// Changes only the ones given. The file is not opened for reading, so one that exists only in the cloud stays there, and on a shortcut to another folder the one changed is the shortcut, not what it points to.
pub fn write(row: &Row, dates: Dates) -> io::Result<()> {
    let file = OpenOptions::new()
        .access_mode(FILE_WRITE_ATTRIBUTES)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
        .open(place(row))?;
    let [modified, created, accessed] = dates.map(|date| date.map(moment));
    let mut times = FileTimes::new();
    if let Some(at) = modified {
        times = times.set_modified(at);
    }
    if let Some(at) = created {
        times = times.set_created(at);
    }
    if let Some(at) = accessed {
        times = times.set_accessed(at);
    }
    file.set_times(times)
}

fn moment(ticks: u64) -> SystemTime {
    let since = |ticks: u64| Duration::new(ticks / 10_000_000, (ticks % 10_000_000) as u32 * 100);
    SystemTime::UNIX_EPOCH - Duration::from_secs(snout::build::EPOCH) + since(ticks)
}

/// What did not change: the first one, how many there were and its reason.
#[derive(Debug)]
pub struct Missed {
    pub name: String,
    pub count: usize,
    pub error: io::Error,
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
                    name: String::from_utf8_lossy(&row.name).into_owned(),
                    count: 1,
                    error,
                });
            }
        }
    }
    (done, missed)
}

#[cfg(test)]
mod tests {
    use super::*;

    const AT: u64 = 133_627_968_000_000_000;

    fn row(path: &std::path::Path, is_dir: bool) -> Row {
        let text = |part: &std::ffi::OsStr| part.to_str().unwrap().into();
        Row {
            is_dir,
            name: text(path.file_name().unwrap()),
            folder: text(path.parent().unwrap().as_os_str()),
            ..Default::default()
        }
    }

    #[test]
    fn only_the_requested_dates_change() {
        let folder = std::env::temp_dir().join(format!("snout-datas-{}", std::process::id()));
        std::fs::create_dir_all(folder.join("sub")).unwrap();
        let path = folder.join("ação.txt");
        std::fs::write(&path, "nada").unwrap();
        // A read-only mark protects the contents, not the dates.
        let mut locked = std::fs::metadata(&path).unwrap().permissions();
        locked.set_readonly(true);
        std::fs::set_permissions(&path, locked.clone()).unwrap();
        let file = row(&path, false);
        let before = read(&file).unwrap();
        write(&file, [None, Some(AT + 1), None]).unwrap();
        assert_eq!(read(&file).unwrap()[..2], [before[0], AT + 1]);
        write(&file, [Some(AT), None, Some(AT + 20_000_000)]).unwrap();
        assert_eq!(read(&file).unwrap()[..2], [AT, AT + 1]);

        let gone = row(&folder.join("sumiu.txt"), false);
        let sub = row(&folder.join("sub"), true);
        let rows = [gone.clone(), sub.clone(), gone, file];
        let (done, missed) = write_all(&rows, [Some(AT + 7), None, None]);
        let missed = missed.unwrap();
        assert_eq!((done, missed.count, &*missed.name), (2, 2, "sumiu.txt"));
        assert_eq!(missed.error.kind(), io::ErrorKind::NotFound);
        assert_eq!(read(&sub).unwrap()[0], AT + 7);
        #[expect(
            clippy::permissions_set_readonly_false,
            reason = "the file belongs to the test"
        )]
        locked.set_readonly(false);
        std::fs::set_permissions(&path, locked).unwrap();
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
