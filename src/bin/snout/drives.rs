//! The disks of the index as the screen shows them and what can be done with each one. The service is what knows about them, and each window is what draws the screen.

use snout::protocol::{Alter, DiskInfo, Standing};
use snout::text::Text;

/// A disk, with what only the system knows about it.
#[derive(Clone, Debug, PartialEq)]
pub struct Drive {
    pub info: DiskInfo,
    /// Its letter and name or, on Linux, where it is mounted.
    pub title: String,
    pub system: String,
}

impl Drive {
    pub fn is_out(&self) -> bool {
        self.info.standing == Standing::Out
    }
}

/// What the button would do with this disk. The last one left cannot be removed.
pub fn turn(all: &[Drive], at: usize) -> Option<Alter> {
    let this = all.get(at)?;
    let serial = this.info.serial;
    if this.is_out() {
        return Some(Alter::TakeIn(serial));
    }
    let mut staying = all.iter().filter(|other| !other.is_out());
    let is_last = staying.all(|other| other.info.serial == serial);
    (!is_last).then_some(Alter::LeaveOut(serial))
}

pub fn standing(t: &Text, drive: &Drive) -> &'static str {
    t.drives_standing[drive.info.standing as usize]
}

/// The line as a screen reader says it.
pub fn spoken(t: &Text, drive: &Drive) -> String {
    let parts = [&drive.title, &drive.system, standing(t, drive)];
    let parts: Vec<&str> = parts.into_iter().filter(|part| !part.is_empty()).collect();
    parts.join(", ")
}

/// What to say after a change that worked.
pub fn done(t: &Text, alter: Alter) -> &'static str {
    match alter {
        Alter::LeaveOut(_) => t.drives_left,
        Alter::TakeIn(_) => t.drives_back,
        Alter::Again => t.drives_reading,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use snout::text::BOTH;

    fn drive(title: &str, serial: u32, standing: Standing) -> Drive {
        Drive {
            info: DiskInfo {
                letter: 'D',
                serial,
                has_journal: true,
                standing,
            },
            title: title.into(),
            system: "NTFS".into(),
        }
    }

    #[test]
    fn last_disk_cannot_be_removed() {
        let mut all = vec![
            drive("C:", 1, Standing::Ready),
            drive("D:", 2, Standing::Reading),
            drive("E:", 3, Standing::Out),
        ];
        assert_eq!(turn(&all, 0), Some(Alter::LeaveOut(1)));
        assert_eq!(turn(&all, 2), Some(Alter::TakeIn(3)));
        assert_eq!(turn(&all, 3), None);
        all[1].info.standing = Standing::Out;
        assert_eq!(turn(&all, 0), None);
        assert_eq!(turn(&all, 1), Some(Alter::TakeIn(2)));
    }

    #[test]
    fn line_of_a_disk_with_no_name_or_answer() {
        let [t, english] = BOTH;
        let mut one = drive("D: Fotos", 2, Standing::Out);
        assert_eq!(spoken(t, &one), "D: Fotos, NTFS, Fora da busca");
        (one.title, one.system) = ("D:".into(), String::new());
        one.info.standing = Standing::Closed;
        assert_eq!(spoken(english, &one), "D:, Couldn't be read");
    }
}
