//! As datas que o disco guarda de cada item: lê e muda. A de criação fica de fora, porque no Linux nenhum programa pode mudá-la.

use super::actions::path_of;
use super::line;
use snout::build::EPOCH;
use snout::calendar::{Habits, clock_of, read_clock, ticks_of};
use snout::protocol::Row;
use std::ffi::CString;
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::MetadataExt;

/// Quando mudou e quando foi aberto pela última vez, em segundos desde 1970.
pub type Dates = [Option<i64>; 2];

/// As duas como a pessoa as escreveria.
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

/// As datas que mudam, ou o primeiro campo que não deu para entender. O que ficou em branco ou como estava não muda.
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

/// Num atalho quem muda é ele, e não o que ele aponta.
fn write(row: &Row, dates: Dates) -> io::Result<()> {
    let path = CString::new(path_of(row).as_os_str().as_bytes())?;
    let [modified, accessed] = dates.map(|date| libc::timespec {
        tv_sec: date.unwrap_or(0),
        tv_nsec: if date.is_some() { 0 } else { libc::UTIME_OMIT },
    });
    let times = [accessed, modified];
    // SAFETY: o caminho termina em zero, e são as duas datas que a chamada espera.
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

/// O que não mudou: o primeiro, quantos foram e o motivo dele.
#[derive(Debug, PartialEq)]
pub struct Missed {
    pub name: String,
    pub count: usize,
    pub error: i32,
}

/// Quantos mudaram e, se algum não mudou, qual.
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
    fn so_mudam_as_datas_pedidas() {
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
        // Uma pasta também tem as dela, e um que não existe é contado.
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
    fn o_que_se_escreve_vira_data_e_volta_igual() {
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
        // Sem a hora, é o começo do dia, e com o ano na frente vale em qualquer idioma.
        let day = wanted(["2026-01-02", ""], &empty).unwrap()[0].unwrap();
        assert!(shown(day).contains("00:00:00"));
    }
}
