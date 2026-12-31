//! The list the window dictates: what it read inside the files, which the service can't open, becomes a list like the others.
//!
//! The window runs the search for what the index can answer, goes through the hits and says which positions stay. The list they come from is stored along with it, frozen while the reading isn't finished. After that, when the disk changes, the service runs the search again, keeps what was already looked at and tells the window only what is left to look at.

use super::{Engine, Found, List, STRETCH, Session, Source};
use crate::catalog::Catalog;
use crate::chosen::{Chosen, MAX_RANGES, Selection};
use crate::protocol::{Keep, MAX_ROWS, Reply};
use std::ops::Range;
use std::sync::Arc;
use std::sync::atomic::Ordering;

pub(super) struct Kept {
    /// The list the positions come from.
    pub base: Arc<Found>,
    /// How many were dictated. The ones that come after are the rest of `base`.
    own: usize,
    is_ranked: bool,
    has_rest: bool,
    pub is_over: bool,
    /// When `base` was made, in seconds since 1970. Whatever is written after that has to be looked at again.
    since: u32,
    /// What it hasn't looked at yet, and what it is looking at now.
    waiting: Vec<u32>,
    asked: Vec<u32>,
}

impl Kept {
    pub fn has_news(&self) -> bool {
        self.is_over && !self.waiting.is_empty()
    }
}

/// What has been dictated and doesn't hold yet, and from which list.
#[derive(Default)]
pub(super) struct Draft {
    list: u64,
    places: Vec<u32>,
}

/// A yes or no for each item, by its number.
struct Marks(Vec<u64>);

impl Marks {
    fn new(catalog: &Catalog) -> Self {
        Self(vec![0; catalog.numbers() / 64 + 1])
    }

    fn of(catalog: &Catalog, items: impl IntoIterator<Item = u32>) -> Self {
        let mut out = Self::new(catalog);
        for item in items {
            out.add(catalog, item);
        }
        out
    }

    /// Returns whether the item was not there yet.
    fn add(&mut self, catalog: &Catalog, item: u32) -> bool {
        let at = catalog.number(item);
        let word = &mut self.0[at / 64];
        let is_new = *word >> (at & 63) & 1 == 0;
        *word |= 1 << (at & 63);
        is_new
    }

    fn has(&self, catalog: &Catalog, item: u32) -> bool {
        let at = catalog.number(item);
        self.0[at / 64] >> (at & 63) & 1 == 1
    }
}

impl Found {
    /// The whole list in screen order, one piece at a time.
    fn each(&self, descending: bool) -> impl Iterator<Item = u32> {
        let starts = (0..self.len()).step_by(STRETCH);
        starts.flat_map(move |at| self.page(at..at + STRETCH, descending))
    }

    /// The items at these positions. Neighboring ones are read together.
    fn at(&self, places: &[u32], descending: bool) -> Vec<u32> {
        let mut out = Vec::with_capacity(places.len());
        for run in places.chunk_by(|a, b| a.checked_add(1) == Some(*b)) {
            let first = run[0] as usize;
            out.extend(self.page(first..first + run.len(), descending));
        }
        out
    }

    /// A list with only these items of `base`, which may come repeated.
    fn dictated(
        catalog: &Catalog,
        kept: Kept,
        items: Vec<u32>,
        number: u64,
        descending: bool,
    ) -> Self {
        let base = kept.base.clone();
        let mut marks = Marks::new(catalog);
        let mut list: Vec<u32> = if kept.is_ranked {
            let is_new = |item: &u32| marks.add(catalog, *item);
            items.into_iter().filter(is_new).collect()
        } else {
            marks = Marks::of(catalog, items);
            let is_in = |item: &u32| marks.has(catalog, *item);
            base.each(descending).filter(is_in).collect()
        };
        let own = list.len();
        let space = if kept.has_rest {
            let is_left = |item: &u32| !marks.has(catalog, *item);
            list.extend(base.each(descending).filter(is_left));
            base.space
        } else {
            let alive = list.iter().copied();
            let alive: Vec<u32> = alive
                .filter(|item| catalog.is_same(*item, base.version))
                .collect();
            catalog.space_of(&alive)
        };
        if descending {
            list.reverse();
        }
        Self {
            number,
            list: List::Sorted(list),
            space,
            epoch: base.epoch,
            version: base.version,
            at: base.at,
            cost: base.cost,
            is_short: base.is_short,
            day: base.day,
            is_rolling: base.is_rolling,
            kept: Some(Kept { own, ..kept }),
        }
    }

    /// The same dictated list after the disk changed. `new` is the search run again, and it is what stays if this one is not dictated.
    pub(super) fn again(
        &self,
        catalog: &Catalog,
        new: Found,
        number: u64,
        now: u32,
        descending: bool,
    ) -> Found {
        let Some(old) = &self.kept else {
            return new;
        };
        let current = self.tracker(catalog);
        let here = Marks::of(catalog, new.each(descending));
        let still = |items: &mut dyn Iterator<Item = u32>| -> Vec<u32> {
            let items = items.filter_map(&current);
            items.filter(|item| here.has(catalog, *item)).collect()
        };
        let items = still(&mut self.each(descending).take(old.own));
        let mut waiting = still(&mut old.waiting.iter().chain(&old.asked).copied());
        // In a list that is only sorted, newcomers go to the end with the others nobody has looked at.
        if !old.has_rest {
            let is_new = |item: &u32| catalog.came_back(*item, self.version);
            let known = still(&mut old.base.each(descending).filter(|item| !is_new(item)));
            let known = Marks::of(catalog, known);
            let is_old = |item: u32| known.has(catalog, item) && catalog.data(item).1 < old.since;
            waiting.extend(new.each(descending).filter(|item| !is_old(*item)));
        }
        let kept = Kept {
            base: Arc::new(new),
            waiting,
            asked: Vec::new(),
            since: now,
            ..*old
        };
        Self::dictated(catalog, kept, items, number, descending)
    }
}

impl Session {
    /// Adds one more piece of what the window dictates and, if it is the last, swaps the list.
    pub(super) fn keep<S: Source>(
        &mut self,
        engine: &Engine<S>,
        keep: Keep,
        list: u64,
        first: u32,
        count: u32,
    ) -> Reply {
        let state = engine.lock();
        let is_base = |found: &Found| {
            let kept = found.kept.as_ref();
            found.epoch == state.epoch && kept.map_or(found, |kept| &kept.base).number == list
        };
        let is_base = |found: &mut Found| is_base(found);
        let Some(catalog) = &state.catalog else {
            return Reply::Busy;
        };
        let Some(mut found) = self.found.take_if(is_base) else {
            self.draft = Draft::default();
            return Reply::Gone;
        };
        let total = found.kept.as_ref().map_or(&found, |kept| &kept.base).len();
        if self.draft.list != list {
            self.draft = Draft {
                list,
                places: Vec::new(),
            };
        }
        // The sender can be any program: without this, repeating positions would fill the service's memory.
        let is_fine = keep.places.iter().all(|at| (*at as usize) < total)
            && self.draft.places.len() + keep.places.len() <= total;
        if !is_fine {
            self.draft = Draft::default();
            self.found = Some(found);
            return Reply::Gone;
        }
        self.draft.places.extend(&keep.places);
        if !keep.is_last {
            self.found = Some(found);
            return Reply::Done;
        }
        let mut places = std::mem::take(&mut self.draft).places;
        let descending = self.search.descending;
        let mut old = Vec::new();
        let mut kept = match found.kept.take() {
            Some(kept) => {
                old.extend(found.each(descending).take(kept.own));
                // If something is selected in it, the window will still ask where it ended up.
                self.older = Some(found);
                kept
            }
            None => Kept {
                base: Arc::new(found),
                own: 0,
                is_ranked: false,
                has_rest: false,
                is_over: false,
                since: state.source.as_ref().map_or(0, Source::now),
                waiting: Vec::new(),
                asked: Vec::new(),
            },
        };
        if !keep.is_ranked {
            places.sort_unstable();
        }
        let given = kept.base.at(&places, descending);
        // What it has just looked at again only stays if it came now.
        let asked = Marks::of(catalog, kept.asked.drain(..));
        let old = old.into_iter().filter(|i| !asked.has(catalog, *i));
        let items = if keep.is_ranked {
            given.into_iter().chain(old).collect()
        } else {
            old.chain(given).collect()
        };
        kept.is_ranked |= keep.is_ranked;
        (kept.has_rest, kept.is_over) = (keep.has_rest, keep.is_over);
        let number = engine.number();
        let new = Found::dictated(catalog, kept, items, number, descending);
        self.found = Some(new);
        engine.has_leftover.store(true, Ordering::Relaxed);
        let range = first as usize..first.saturating_add(count.min(MAX_ROWS)) as usize;
        let reply = self.found.as_ref().map(|found| {
            let nothing = Selection::default();
            self.reply(catalog, found, range, &nothing, 0)
        });
        drop(state);
        self.choose(engine, Selection::default());
        reply.unwrap_or(Reply::Gone)
    }

    /// Hands the window what it hasn't looked at yet. What doesn't fit waits for next time.
    pub(super) fn news<S: Source>(&mut self, engine: &Engine<S>, list: u64) -> Reply {
        let state = engine.lock();
        let Some(catalog) = &state.catalog else {
            return Reply::Busy;
        };
        let found = self.found.as_mut();
        let found = found.filter(|f| f.epoch == state.epoch && f.number == list);
        let Some(kept) = found.and_then(|found| found.kept.as_mut()) else {
            return Reply::Gone;
        };
        if !kept.has_news() {
            return Reply::Same;
        }
        let descending = self.search.descending;
        let wanted = Marks::of(catalog, kept.waiting.drain(..));
        let mut places = Vec::new();
        for (at, item) in (0..).zip(kept.base.each(descending)) {
            if !wanted.has(catalog, item) {
                continue;
            }
            let is_next = places
                .last()
                .is_some_and(|range: &Range<u32>| range.end == at);
            if !is_next && places.len() == MAX_RANGES {
                kept.waiting.push(item);
                continue;
            }
            match places.last_mut().filter(|_| is_next) {
                Some(range) => range.end += 1,
                None => places.push(at..at + 1),
            }
            kept.asked.push(item);
        }
        kept.is_over = false;
        let (base, total) = (kept.base.number, kept.base.len() as u32);
        let selection = std::mem::take(&mut self.selection);
        self.choose(engine, selection);
        Reply::News(base, total, Chosen::new(places).unwrap_or_default())
    }
}
