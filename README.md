<p align="center">
  <img src="assets/snout.png" width="112" alt="The Snout logo, an amber cat snout">
</p>

<h1 align="center">Snout</h1>

<p align="center">
  <b>Instant file search for Windows and Linux, light on memory.</b>
</p>

<p align="center">
  <img src="https://img.shields.io/badge/version-0.1.0-f2b33d?style=flat-square&labelColor=4a4640" alt="Version 0.1.0">
  <img src="https://img.shields.io/badge/Windows-11-f2b33d?style=flat-square&labelColor=4a4640" alt="Windows 11">
  <img src="https://img.shields.io/badge/Linux-Wayland_and_X11-f2b33d?style=flat-square&labelColor=4a4640" alt="Linux, on Wayland and X11">
  <img src="https://img.shields.io/badge/made_in-Rust-f2b33d?style=flat-square&labelColor=4a4640" alt="Made in Rust">
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-GPL_3.0-f2b33d?style=flat-square&labelColor=4a4640" alt="License: GPL 3.0"></a>
</p>

<p align="center">
  <a href="#install">Install</a> ·
  <a href="#search">Search</a> ·
  <a href="#documentation">Documentation</a> ·
  <a href="CONTRIBUTING.md">Contributing</a> ·
  <a href="README.pt-BR.md">Português</a>
</p>

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: light)" srcset="docs/light.png">
    <img src="docs/window.png" alt="Snout searching for &quot;in&quot;">
  </picture>
</p>

Snout finds any file on your computer as you type. It is inspired by [Everything](https://www.voidtools.com) and written from scratch in Rust.

## Features

- Search by name, folder, size, date or the text inside the file
- Wildcards, regular expressions, duplicates and empty folders
- Thumbnails and a preview pane
- Rename, copy, move and delete, one or many at once
- Tabs, favorites and history
- Command line, and a web page if you turn it on
- English and Portuguese, light and dark

![Search results as thumbnails](docs/grid.png)

## Performance

| | Snout | Everything 1.5 |
|---|---|---|
| Memory, window open | 6 to 8 MB | 90 to 169 MB |
| Search by name | 2.5 to 2.8 ms | 1.7 to 3.1 ms |
| Regular expression | 7 to 8 ms | 13 to 42 ms |
| New file on screen | 6 ms | 5 ms |

Everything still responds faster while you type, and by size and date. See [how it was measured](docs/measurements.md).

## Install

Get the latest version from the [releases page](https://github.com/thomassolcia/snout/releases).

- **Windows 11**: open `snout-setup.exe`. It isn't signed yet, so Windows may warn you. Choose "More info" and "Run anyway".
- **Ubuntu, Debian and similar**: `sudo apt install ./snout_*.deb`
- **Other Linux systems**: extract the `.tar.gz` and run `sudo sh install.sh` inside it.

To build it yourself with stable [Rust](https://rustup.rs), run `package.ps1` on Windows, with the Microsoft C++ build tools, or [`package.sh`](docs/linux.md#build) on Linux.

## Search

| Search | Finds |
|---|---|
| `beach photo` | both words, in any order |
| `photo\|video` | either one |
| `!backup` | names without this word |
| `*.jpg` | by extension |
| `photos\beach` | part of the path |
| `size:>1gb` | by size |
| `date:today` | by date |
| `content:invoice` | by the text inside |
| `repeated:` | duplicates |

Mix them freely: `picture: size:>5mb date:2024 !backup`. There is more in the [search guide](docs/search.md), or press F1 in the app.

## Documentation

- [Features](docs/features.md)
- [Search guide](docs/search.md)
- [Keyboard shortcuts](docs/shortcuts.md)
- [Linux](docs/linux.md)
- [How it works](docs/how-it-works.md)
- [Known limits](docs/limits.md)

## Contributing

Bug reports and pull requests are welcome. Start with the [contributing guide](CONTRIBUTING.md).

## License

[GPL 3.0 or later](LICENSE). Snout is not affiliated with voidtools.
