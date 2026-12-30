//! Plays the part of the service with an ordinary folder, without administrator. It is for working on the window and for taking the README screenshots without showing anyone's files.
//!
//! `cargo run --example folder -- <folder>` and, in another terminal, `cargo run`. It reads the folder only once and does not follow changes.

#[cfg(windows)]
#[path = "../tests/common/folder.rs"]
mod folder;

#[cfg(not(windows))]
fn main() {}

#[cfg(windows)]
fn main() -> std::io::Result<()> {
    let folder = std::env::args_os()
        .nth(1)
        .ok_or_else(|| std::io::Error::other("usage: folder <full path>"))?;
    folder::serve(folder.into(), snout::protocol::PIPE, |text| {
        println!("{text}")
    })
}
