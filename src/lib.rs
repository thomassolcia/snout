//! Motor de busca de arquivos: lê a MFT, monta um índice compacto e procura nele.

pub mod bits;
pub mod build;
pub mod catalog;
pub mod fold;
pub mod index;
pub mod journal;
pub mod map;
pub mod mft;
pub mod names;
pub mod scan;
pub mod search;
#[cfg(windows)]
pub mod volume;

#[cfg(test)]
mod simulation;
