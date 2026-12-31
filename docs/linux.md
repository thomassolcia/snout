# Linux

Snout runs on Wayland and X11, and does almost everything it does on Windows. It needs Linux 5.9 or newer, with systemd.

![Snout on Linux](linux-window.png)

## Build

On Ubuntu or Debian, with stable [Rust](https://rustup.rs):

```bash
sudo apt install build-essential pkg-config dpkg-dev libfreetype-dev libharfbuzz-dev libfontconfig-dev libpng-dev libxkbcommon-dev
sh package.sh
```

## Install

The `.deb` is for Ubuntu, Debian and the like:

```bash
sudo apt install ./snout_0.1.0_amd64.deb
```

The `.tar.gz` is for the others. Extract it and run, inside its folder:

```bash
sudo sh install.sh
```

To remove it, use `sudo apt purge snout` or `sudo sh install.sh remove`.

## Run without installing

```bash
cargo build --release
sudo target/release/snout-service serve /var/lib/snout
target/release/snout
```

The service stays in one terminal and the window goes in another.

## Limits

- Network folders are not searched.
- The notice of a new version needs `curl` or `wget`.
- On an exFAT disk, a change can take 45 seconds to appear.
- There is no "Search here" in the file manager.
- On Wayland, a program can't keep itself in front of the others.
- The tray icon needs a desktop that shows them. GNOME needs the AppIndicator extension.
- Typing in Chinese, Japanese and other languages that use an input method doesn't work yet.
- It was only tested on virtual screens, not on a computer with only Linux.
- There is no ready package for ARM.
