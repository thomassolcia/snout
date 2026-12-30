//! Um mouse de mentira para testar os protótipos numa tela virtual do sway. Lê da entrada uma ordem por linha: `vai x y`, `aperta`, `solta`, `clica x y` e `roda passos`.
#![allow(dead_code, reason = "o mouse só usa parte da conversa")]

#[path = "proprio/wire.rs"]
mod wire;

use std::io;
use std::thread::sleep;
use std::time::Duration;
use wire::{Arg::*, DISPLAY, Wire};

fn main() -> io::Result<()> {
    let mut wire = Wire::open()?;
    let registry = wire.make(DISPLAY, 1, &[]);
    let end = wire.make(DISPLAY, 0, &[]);
    wire.flush()?;
    let mut manager = 0;
    'found: loop {
        for mut event in wire.read()? {
            if event.object == end {
                break 'found;
            }
            if event.object == registry {
                let (name, interface) = (event.u(), event.text());
                if interface == "zwlr_virtual_pointer_manager_v1" {
                    manager = wire.new_id();
                    let args = [U(name), S(&interface), U(1), U(manager)];
                    wire.send(registry, 0, &args);
                }
            }
        }
    }
    if manager == 0 {
        return Err(io::ErrorKind::Unsupported.into());
    }
    let mouse = wire.new_id();
    wire.send(manager, 0, &[U(0), U(mouse)]);
    wire.flush()?;
    for line in io::stdin().lines() {
        let line = line?;
        let mut words = line.split_whitespace();
        let order = words.next().unwrap_or_default();
        let mut number = || words.next().and_then(|w| w.parse().ok()).unwrap_or(0i32);
        if matches!(order, "vai" | "clica") {
            let (x, y) = (number() as u32, number() as u32);
            // Onde, numa tela de 1280 por 800.
            wire.send(mouse, 1, &[U(0), U(x), U(y), U(1280), U(800)]);
            wire.send(mouse, 4, &[]);
        }
        for (is_asked, down) in [
            (matches!(order, "aperta" | "clica"), 1),
            (matches!(order, "solta" | "clica"), 0),
        ] {
            if is_asked {
                wire.flush()?;
                sleep(Duration::from_millis(20));
                wire.send(mouse, 2, &[U(0), U(0x110), U(down)]);
                wire.send(mouse, 4, &[]);
            }
        }
        if order == "roda" {
            for _ in 0..number() {
                wire.send(mouse, 5, &[U(0)]);
                wire.send(mouse, 7, &[U(0), U(0), I(15 * 256), I(1)]);
                wire.send(mouse, 4, &[]);
                wire.flush()?;
                sleep(Duration::from_millis(16));
            }
        }
        wire.flush()?;
        println!("{order}");
    }
    Ok(())
}
