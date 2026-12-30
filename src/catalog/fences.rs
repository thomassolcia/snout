//! What a search does not show on Linux: what is inside the folders an account cannot open and what is in the Trash.
//!
//! The index only notes which folders are not open to everyone, which are few. Who can open each one is for the system to say, on the spot, for the account that is asking.

use super::Catalog;
use super::named::code;
use crate::attributes::SHUT;
use crate::slash::IS_UNIX;

/// The two folders every Trash must have, by the rule that Linux programs follow.
const INFO: &[u8] = b"info";
const FILES: &[u8] = b"files";

/// Whether all the characters of this text are digits, as in the number of an account.
fn is_number(text: &[u8]) -> bool {
    !text.is_empty() && text.iter().all(u8::is_ascii_digit)
}

impl Catalog {
    /// While this number does not change, the folders are the same and whoever could open each one still can.
    pub(crate) fn fences(&self) -> u64 {
        self.fences
    }

    /// Someone touched this folder. If it was already not open to everyone, it may have changed owners, and the index does not keep that.
    pub(crate) fn doubt_fence(&mut self, folder: u32) {
        let is_shut = self.is_dir(folder) && self.marks_of(folder) & SHUT != 0;
        self.fences += is_shut as u64;
    }

    /// The folders that not everyone can open.
    pub(crate) fn shut_folders(&self) -> Vec<u32> {
        let v = self.view();
        let mut out = Vec::new();
        let is_shut = |item: &u32| self.is_alive(*item) && self.marks_of(*item) & SHUT != 0;
        let mut item = v.folder.next_one(0, v.items);
        while item < v.items {
            out.extend(Some(item as u32).filter(is_shut));
            item = v.folder.next_one(item + 1, v.items);
        }
        let recent = self.recent.iter().enumerate().filter(|(_, r)| r.is_dir);
        out.extend(recent.map(|(at, _)| Self::recent_ref(at)).filter(is_shut));
        out
    }

    /// The Trash folders: that of each account, called `Trash`, and those of the other disks, in `.Trash-1000` or in `.Trash/1000`.
    pub(crate) fn trashes(&self) -> Vec<u32> {
        if !IS_UNIX {
            return Vec::new();
        }
        let v = self.view();
        let indexed = v.names.find(INFO).map_or(0..0, |name| v.items_named(name));
        let indexed = indexed.map(|item| item as u32);
        let recent = self.recents(0, code(INFO)).into_iter();
        let recent = recent.filter(|item| self.is_named(*item, |name| name == INFO));
        let info = indexed.chain(recent);
        let info = info.filter(|item| self.is_alive(*item) && self.is_dir(*item));
        let mut out: Vec<u32> = info.map(|item| self.parent(item)).collect();
        out.retain(|folder| self.is_trash(*folder) && self.folder_named(*folder, FILES).is_some());
        out
    }

    fn is_trash(&self, folder: u32) -> bool {
        self.is_named(folder, |name| {
            let of_disk = name.strip_prefix(b".Trash-");
            name == b"Trash" || of_disk.is_some_and(is_number)
        }) || self.is_named(folder, is_number)
            && self.is_named(self.parent(folder), |name| name == b".Trash")
    }

    fn is_named(&self, item: u32, is_it: impl Fn(&[u8]) -> bool) -> bool {
        let mut name = Vec::new();
        self.read_name(item, &mut name);
        is_it(&name)
    }
}
