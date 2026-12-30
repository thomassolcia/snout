//! Um mouse de mentira para testar a janela do Linux numa tela virtual do sway. Lê da entrada uma ordem por linha: `vai x y`, `aperta`, `solta`, `clica x y`, `direito x y`, `duplo x y`, `roda passos` e `lado passos`, com passos negativos para voltar.

#[cfg(target_os = "linux")]
#[allow(dead_code, reason = "o mouse só usa parte da conversa")]
#[path = "../src/bin/snout/linux/wire.rs"]
mod wire;

#[cfg(target_os = "linux")]
fn main() -> std::io::Result<()> {
    mouse::run()
}

#[cfg(not(target_os = "linux"))]
fn main() {
    eprintln!("este mouse só funciona no Linux");
}

#[cfg(target_os = "linux")]
mod mouse {
    use super::wire::{Arg::*, DISPLAY, Wire};
    use std::io;
    use std::thread::sleep;
    use std::time::Duration;

    const LEFT: u32 = 0x110;
    const RIGHT: u32 = 0x111;

    pub fn run() -> io::Result<()> {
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
            if matches!(order, "vai" | "clica" | "direito" | "duplo") {
                let (x, y) = (number() as u32, number() as u32);
                // Onde, numa tela de 1280 por 800. Vai em dois passos, porque um mouse de verdade não chega num ponto e para.
                for x in [x.saturating_sub(1), x] {
                    wire.send(mouse, 1, &[U(0), U(x), U(y), U(1280), U(800)]);
                    wire.send(mouse, 4, &[]);
                }
            }
            let (button, moves): (u32, &[u32]) = match order {
                "aperta" => (LEFT, &[1]),
                "solta" => (LEFT, &[0]),
                "clica" => (LEFT, &[1, 0]),
                "duplo" => (LEFT, &[1, 0, 1, 0]),
                "direito" => (RIGHT, &[1, 0]),
                _ => (0, &[]),
            };
            for down in moves {
                wire.flush()?;
                sleep(Duration::from_millis(20));
                wire.send(mouse, 2, &[U(0), U(button), U(*down)]);
                wire.send(mouse, 4, &[]);
            }
            if let "roda" | "lado" = order {
                let (steps, axis) = (number(), u32::from(order == "lado"));
                for _ in 0..steps.abs() {
                    let step = steps.signum();
                    wire.send(mouse, 5, &[U(0)]);
                    wire.send(mouse, 7, &[U(0), U(axis), I(step * 15 * 256), I(step)]);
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
}
