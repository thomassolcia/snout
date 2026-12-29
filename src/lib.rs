//! Motor de busca de arquivos: lê a MFT, monta um índice compacto e procura nele.

pub mod attributes;
pub mod bits;
pub mod build;
pub mod calendar;
pub mod catalog;
pub mod changes;
pub mod chosen;
#[cfg(windows)]
pub mod client;
#[cfg(windows)]
pub mod com;
pub mod dates;
#[cfg(windows)]
pub mod design;
#[cfg(windows)]
pub mod disks;
pub mod fold;
#[cfg(windows)]
pub mod hotkey;
pub mod how;
pub mod index;
pub mod journal;
pub mod kind;
pub mod listing;
pub mod map;
#[cfg(windows)]
pub mod memory;
pub mod mft;
pub mod names;
#[cfg(windows)]
pub mod paint;
#[cfg(windows)]
pub mod panel;
pub mod pattern;
pub mod phrase;
#[cfg(windows)]
pub mod pipe;
#[cfg(windows)]
pub mod prefs;
#[cfg(windows)]
pub mod process;
pub mod protocol;
pub mod regex;
pub mod scan;
pub mod search;
pub mod server;
#[cfg(windows)]
pub mod service;
#[cfg(windows)]
pub mod setup;
pub mod terms;
#[cfg(windows)]
pub mod text;
#[cfg(windows)]
pub mod theme;
mod tree;
#[cfg(windows)]
pub mod volume;

#[cfg(test)]
mod simulation;
