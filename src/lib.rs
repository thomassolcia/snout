//! Motor de busca de arquivos: lê a MFT, monta um índice compacto e procura nele.

pub mod attributes;
pub mod bits;
pub mod build;
pub mod calendar;
pub mod catalog;
pub mod changes;
pub mod chosen;
pub mod client;
#[cfg(windows)]
pub mod com;
pub mod command;
pub mod content;
pub mod dates;
pub mod design;
#[cfg(windows)]
pub mod disks;
pub mod efu;
#[cfg(windows)]
pub mod explorer;
pub mod fold;
#[cfg(windows)]
pub mod fonts;
#[cfg(windows)]
pub mod format;
#[cfg(windows)]
pub mod hotkey;
pub mod how;
pub mod index;
pub mod journal;
pub mod kind;
pub mod linux;
pub mod listing;
pub mod lists;
pub mod local;
pub mod map;
pub mod measure;
#[cfg(any(unix, test))]
pub mod media;
pub mod memory;
pub mod mft;
pub mod names;
pub mod needle;
#[cfg(windows)]
pub mod paint;
pub mod palette;
#[cfg(windows)]
pub mod panel;
pub mod pattern;
pub mod phrase;
#[cfg(windows)]
pub mod pipe;
#[cfg(unix)]
#[path = "linux/pipe.rs"]
pub mod pipe;
#[cfg(windows)]
pub mod prefs;
/// As preferências que são um número só.
#[cfg(unix)]
pub mod prefs {
    pub use crate::shelf::{home, keep, number};
}
#[cfg(windows)]
pub mod process;
#[cfg(unix)]
#[path = "linux/process.rs"]
pub mod process;
pub mod property;
pub mod protocol;
pub mod regex;
#[cfg(windows)]
pub mod runs;
/// No Linux o Snout ainda não conta as aberturas, e quem pergunta por elas recebe um aviso antes de chegar aqui.
#[cfg(unix)]
pub mod runs {
    use std::collections::HashMap;

    pub const KEY: &str = "";

    #[derive(Clone, Copy, Debug, Default, PartialEq)]
    pub struct Run {
        pub count: u32,
        pub last: u64,
    }

    pub fn get(_: &str, _: &[u8]) -> Run {
        Run::default()
    }

    pub fn all(_: &str) -> HashMap<Vec<u8>, Run> {
        HashMap::new()
    }
}
#[cfg(windows)]
pub mod saved;
pub mod scan;
pub mod search;
pub mod seek;
pub mod server;
#[cfg(windows)]
pub mod service;
#[cfg(windows)]
pub mod setup;
pub mod sheet;
#[cfg(windows)]
pub mod shelf;
#[cfg(unix)]
#[path = "linux/shelf.rs"]
pub mod shelf;
pub mod sieve;
pub mod slash;
#[cfg(windows)]
pub mod terminal;
pub mod terms;
pub mod text;
#[cfg(windows)]
pub mod theme;
mod tree;
pub mod units;
#[cfg(windows)]
pub mod volume;
#[cfg(windows)]
pub mod web;
pub mod zip;

#[cfg(test)]
mod simulation;
