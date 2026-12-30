//! Faz o papel do serviço com uma pasta comum, sem administrador. Serve para mexer na janela e para tirar as capturas do README sem mostrar os arquivos de ninguém.
//!
//! `cargo run --example pasta -- <pasta>` e, em outro terminal, `cargo run`. Ele lê a pasta uma vez só e não acompanha mudanças.

#[cfg(windows)]
#[path = "../tests/comum/pasta.rs"]
mod pasta;

#[cfg(not(windows))]
fn main() {}

#[cfg(windows)]
fn main() -> std::io::Result<()> {
    let folder = std::env::args_os()
        .nth(1)
        .ok_or_else(|| std::io::Error::other("uso: pasta <caminho completo>"))?;
    pasta::serve(folder.into(), snout::protocol::PIPE, |text| {
        println!("{text}")
    })
}
