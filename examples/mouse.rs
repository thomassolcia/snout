//! A fake mouse to test the Linux window on a virtual sway screen. Reads one command per line from the input: `move x y`, `press`, `release`, `click x y`, `right x y`, `double x y`, `wheel steps` and `side steps`, with negative steps to go back.

#[cfg(target_os = "linux")]
#[allow(dead_code, reason = "the mouse uses only part of the conversation")]
#[path = "../src/bin/snout/linux/wire.rs"]
mod wire;

#[cfg(target_os = "linux")]
fn main() -> std::io::Result<()> {
    mouse::run()
}

#[cfg(not(target_os = "linux"))]
fn main() {
    eprintln!("this mouse only works on Linux");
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
            if matches!(order, "move" | "click" | "right" | "double") {
                let (x, y) = (number() as u32, number() as u32);
                // Where, on a 1280 by 800 screen. It goes in two steps, because a real mouse does not arrive at a pixel and stop.
                for x in [x.saturating_sub(1), x] {
                    wire.send(mouse, 1, &[U(0), U(x), U(y), U(1280), U(800)]);
                    wire.send(mouse, 4, &[]);
                }
            }
            let (button, moves): (u32, &[u32]) = match order {
                "press" => (LEFT, &[1]),
                "release" => (LEFT, &[0]),
                "click" => (LEFT, &[1, 0]),
                "double" => (LEFT, &[1, 0, 1, 0]),
                "right" => (RIGHT, &[1, 0]),
                _ => (0, &[]),
            };
            for down in moves {
                wire.flush()?;
                sleep(Duration::from_millis(20));
                wire.send(mouse, 2, &[U(0), U(button), U(*down)]);
                wire.send(mouse, 4, &[]);
            }
            if let "wheel" | "side" = order {
                let (steps, axis) = (number(), u32::from(order == "side"));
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
