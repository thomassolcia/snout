//! O que só o Linux precisa. O que não chama o sistema compila em todo lugar, para poder ser testado fora dele.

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
