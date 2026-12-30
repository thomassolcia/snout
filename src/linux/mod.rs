//! What only Linux needs. Whatever makes no system calls builds everywhere, so it can be tested outside Linux.

#[cfg(unix)]
pub mod account;
#[cfg(unix)]
pub mod cage;
pub mod diary;
#[cfg(unix)]
pub mod files;
pub mod mounts;
pub mod notify;
#[cfg(unix)]
pub mod service;
#[cfg(unix)]
pub mod start;
#[cfg(unix)]
pub mod system;
pub mod trail;
pub mod tree;
pub mod walk;
