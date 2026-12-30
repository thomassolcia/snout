//! The search that has to open the files. Another process is the one that opens them, and here we only decide when to start, when to look again at what changed and what the status bar says meanwhile.

use super::*;
use crate::sift::{Over, Progress, Sift, Stage};
use snout::local::Want;
use snout::sieve::Job;

/// How long to wait before looking at what changed on disk: at least this, and so many times what the whole read took. These are the numbers from Windows.
const FRESH_AFTER: Duration = Duration::from_secs(5);
const FRESH_COST: u32 = 20;

/// The read of this search, and the time to read what is new.
#[derive(Default)]
pub struct Inside {
    sift: Option<Sift>,
    pub due: Option<Instant>,
}

impl Window {
    /// Starts reading the files, if the service found a list that nobody has sifted yet, or sets the time to read what changed in it.
    pub(super) fn look_into(&mut self, view: &View) {
        let is_wanted = (self.parts.wants.is_some() || self.extras.order.is_some())
            && self.parts.unclear.is_none()
            && view.serial == self.serial;
        if !is_wanted || view.status != Status::Ready {
            return;
        }
        let now = self.inside.sift.as_ref();
        if let Some(total) = view.base {
            if total > 0 && !now.is_some_and(|sift| sift.list == view.list) {
                self.read_inside(view.list, Over::All(total));
            }
            return;
        }
        let is_going = now.is_some_and(|sift| sift.stage() == Stage::Going);
        // Once the time is set it can't change, otherwise a disk that never stops changing would never be read.
        if view.has_news && !is_going && self.inside.due.is_none() {
            let cost = now.map_or(Duration::ZERO, Sift::cost);
            self.inside.due = Some(Instant::now() + FRESH_AFTER.max(cost * FRESH_COST));
        }
    }

    fn read_inside(&mut self, list: u64, over: Over) {
        let job = Job {
            text: self.asked.clone(),
            manners: self.settings.manners,
            habits: Habits::current(),
            order: self.extras.order.clone(),
        };
        let bell = self.post.clone();
        // The previous one is cancelled before the new one is born.
        self.inside = Inside::default();
        let sift = Sift::start(self.client.helper(), list, over, job, move || bell.ring());
        self.inside.sift = Some(sift);
    }

    /// It is past time to look at what changed.
    pub(super) fn read_news(&mut self) {
        self.inside.due = None;
        let view = self.client.view();
        if view.has_news && view.serial == self.serial {
            self.read_inside(view.list, Over::News);
        }
    }

    /// Whether the read that builds this list hasn't finished yet. One that only checks what changed doesn't count, because the previous list stays on screen.
    pub(super) fn is_growing(&self) -> bool {
        let sift = self.inside.sift.as_ref();
        sift.is_some_and(|sift| sift.stage() == Stage::Going && !sift.is_again)
    }

    /// Whether someone has already read, or is reading, the files of this search.
    pub(super) fn has_inside(&self) -> bool {
        self.inside.sift.is_some()
    }

    /// What the status bar says while the files are read.
    pub(super) fn reading(&self) -> Option<String> {
        let sift = self.inside.sift.as_ref()?;
        reading(sift.stage(), sift.is_again, sift.progress())
    }

    /// What it says about the ones that couldn't be read.
    pub(super) fn left_unread(&self) -> Option<String> {
        unread(self.inside.sift.as_ref()?.progress())
    }

    /// Adds to the field the term that searches inside files, with the caret between its quotes. If there is one already, the user just goes back to the field.
    pub(super) fn look_inside(&mut self) {
        let mut has_one = false;
        if let Some(wants) = &self.parts.wants {
            wants.wants(&mut |want| has_one |= matches!(want, Want::Content(..)));
        }
        if has_one {
            return self.go_to_field();
        }
        let old = self.asked.trim_end();
        let space = if old.is_empty() { "" } else { " " };
        let new = format!("{old}{space}{}", text().inside.1);
        self.write(&new);
        self.field.go(new.len() - 1, false);
        self.wrote();
    }
}

/// How many files have been read, or that the reading stopped. Rereading only what changed needs no notice.
fn reading(stage: Stage, is_again: bool, now: Progress) -> Option<String> {
    let t = text();
    match stage {
        Stage::Broken => Some(t.look_failed.to_owned()),
        Stage::Going if !is_again => Some(
            t.looking
                .replace('*', &line::number(now.seen.into()))
                .replace('#', &line::number(now.total.into())),
        ),
        _ => None,
    }
}

/// What couldn't be read. Without this, a file with no permission would seem not to have the text.
fn unread(now: Progress) -> Option<String> {
    let t = text();
    let line = match now.unread {
        0 => return None,
        1 => t.unread.to_owned(),
        many => t.unread_many.replace('*', &line::number(many.into())),
    };
    Some(if now.is_lame {
        format!(" · {line} ({})", t.no_pages)
    } else {
        format!(" · {line}")
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_bar_says_what_is_left_and_what_went_unread() {
        let t = text();
        let now = |unread, is_lame| Progress {
            seen: 1200,
            total: 5000,
            unread,
            is_lame,
        };
        let line = reading(Stage::Going, false, now(0, false)).unwrap();
        let [seen, total] = [1200, 5000].map(line::number);
        assert_eq!(line, t.looking.replace('*', &seen).replace('#', &total));
        assert_eq!(reading(Stage::Going, true, now(0, false)), None);
        assert_eq!(reading(Stage::Over, false, now(3, false)), None);
        assert_eq!(
            reading(Stage::Broken, true, now(0, false)).unwrap(),
            t.look_failed
        );
        assert_eq!(unread(now(0, true)), None);
        assert_eq!(unread(now(1, false)).unwrap(), format!(" · {}", t.unread));
        assert!(unread(now(1200, true)).unwrap().contains(t.no_pages));
    }
}
