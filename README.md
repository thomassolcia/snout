<p align="center">
  <img src="assets/snout.png" width="128" alt="The Snout logo, an amber cat snout with light cheeks">
</p>

<h1 align="center">Snout</h1>

<p align="center">
  <b>Instant file search for Windows and Linux that uses very little memory.</b>
</p>

<p align="center">
  <img src="https://img.shields.io/badge/version-0.1.0-f2b33d?style=flat-square&labelColor=4a4640" alt="Version 0.1.0">
  <img src="https://img.shields.io/badge/Windows-11-f2b33d?style=flat-square&labelColor=4a4640" alt="Windows 11">
  <img src="https://img.shields.io/badge/Linux-Wayland_and_X11-f2b33d?style=flat-square&labelColor=4a4640" alt="Linux, on Wayland and X11">
  <img src="https://img.shields.io/badge/made_in-Rust-f2b33d?style=flat-square&labelColor=4a4640" alt="Made in Rust">
  <img src="https://img.shields.io/badge/window_memory-4.4_MB-f2b33d?style=flat-square&labelColor=4a4640" alt="Memory of the window: 4.4 MB">
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-GPL_3.0-f2b33d?style=flat-square&labelColor=4a4640" alt="License: GPL 3.0"></a>
</p>

<p align="center">
  <a href="#install">Install</a> ·
  <a href="#search">Search</a> ·
  <a href="#how-it-works">How it works</a> ·
  <a href="#develop">Develop</a> ·
  <a href="#documentation">Documentation</a> ·
  <a href="README.pt-BR.md">Português</a>
</p>

<p align="center">
  <img src="docs/window.png" alt="The Snout window searching for &quot;in&quot; in a demonstration folder">
</p>

Snout looks through every disk of the computer and redoes the list at each letter you type. The idea is to have what [Everything](https://www.voidtools.com) does best while using as little memory as possible, with a look of its own. It is a separate project, written from scratch in Rust and not affiliated with voidtools.

A snout is what an animal sniffs with: this one finds the file and points at it.

## What it does

- Finds by name, folder, extension, size, date and attributes, with wildcards, "or", "not" and regular expressions.
- Reads the text inside PDFs, Office documents and code, and the details of photos, songs and videos.
- Finds duplicate files and empty folders.
- Shows the results as a list or as thumbnails, with a pane to see a file without opening it.
- Renames, copies, moves and deletes, one item or many at once.
- Keeps favorite and recent searches, and opens several in tabs.
- Also answers in the terminal and, if you turn it on, in the browser.

![The photos of the demonstration folder as thumbnails](docs/grid.png)

The interface is in English and Portuguese, following the system. Each feature is explained in [docs/features.md](docs/features.md).

## Next to Everything

I measured the two on my computer, with about 800,000 files in Snout and 930,000 in the list of Everything 1.5. The memory adds up the service and the open window.

| | Snout | Everything |
|---|---|---|
| Private memory | 6.3 to 8.1 MB | 90.4 to 168.6 MB |
| Search by name | 2.5 to 2.8 ms | 1.7 to 3.1 ms |
| Search by path | 4.4 to 7.4 ms | 2.7 to 20.8 ms |
| Regular expression | 7.1 to 8.0 ms | 13 to 42 ms |

Search by path was measured later, with 1.2 million items in both, and which one comes out ahead depends on what is searched for. In searches by size and date Everything wins: Snout gives up a few milliseconds so as not to keep more lists in memory. The conditions and the other numbers are in [docs/measurements.md](docs/measurements.md).

## Install

There is no version ready to download yet. On Windows, to build the installer you need stable Rust with the Microsoft build tools:

```powershell
powershell -ExecutionPolicy Bypass -File package.ps1
```

At the end the script shows where `snout-setup.exe` is, a 5 MB file with everything inside. It asks for an administrator once, to register the service that reads the disks, and Snout shows up in the Start menu. To remove it, use the Windows list of apps.

On Linux, `sh package.sh` builds a `.deb`, for Ubuntu, Debian and the like, and a `.tar.gz` for the others. What has to be installed first, and how to install and remove it, is in [docs/linux.md](docs/linux.md#installing).

## Search

| Typing | Finds |
|---|---|
| `beach photo` | names with both pieces, in any order |
| `"tax return"` | the whole phrase, with the space |
| `photos\beach` | looks at the folder too |
| `*.jpg` or `ext:jpg;png` | by extension |
| `photo\|video` | either one |
| `!backup` | leaves out what has this in the name |
| `size:>1gb` | by size |
| `date:today` | by the date it was modified |
| `content:"tax return"` | by the text inside the file |
| `repeated:` | the ones that have another with the same name and size |

The terms add up: `picture: size:>5mb date:2024 !backup`. F1 shows more examples, which work with a click. The whole language is in [docs/search.md](docs/search.md), with the names Everything uses, and the keys are in [docs/shortcuts.md](docs/shortcuts.md).

## How it works

A service reads the NTFS file table straight from the disk, which takes about a second, and then follows the changes through the journal Windows itself keeps. The window is another program, with no privileges at all: it asks the service and receives only the rows that are on screen. That is why it uses the same with ten or with seven hundred thousand results.

The index stores each name only once, in a file that Windows can take out of memory when another program needs it. The decisions behind this are in [docs/how-it-works.md](docs/how-it-works.md).

## Good to know

- On Windows it was only tested on 11. On [Linux](docs/linux.md) it does almost everything it does on Windows ([what is left out](docs/linux.md#limits)), but it has only run on virtual screens.
- FAT32 or exFAT USB sticks and network folders have no journal to follow. A change can take 15 seconds to show up on the stick, and a minute on the network.
- An administrator sees, through the search, the names of the files of every account of the computer. The other accounts only see what they can open. The contents are always protected by the system.
- The installer has no digital signature. If it comes from the internet, Windows warns before opening it.

The whole list is in [docs/limits.md](docs/limits.md).

## Develop

```powershell
cargo test
cargo run --example folder -- C:\some\folder
cargo run
```

The `folder` example plays the part of the service with an ordinary folder, without administrator, and has to stay open in one terminal while the window runs in another. If Snout is installed, stop the `snout` service first, because the two use the same pipe. What each test covers, and what was only checked by hand, is in [docs/development.md](docs/development.md).

If you want to report a problem or change something, start with [CONTRIBUTING.md](CONTRIBUTING.md).

## Documentation

| Page | What is in it |
|---|---|
| [What Snout does](docs/features.md) | each feature and the reasons behind the choices |
| [The search language](docs/search.md) | everything the field understands |
| [Shortcuts](docs/shortcuts.md) | the keys it comes with |
| [How it works](docs/how-it-works.md) | the index, the service, the window and the installer |
| [Memory and speed](docs/measurements.md) | the measurements next to Everything |
| [Known limits](docs/limits.md) | what it does not do yet |
| [On Linux](docs/linux.md) | how to install it, what already works and the measurements |
| [For developers](docs/development.md) | how to run and test |
| [The look](docs/design.md) | colors, measures and rules of the screens |

The same pages are [in Portuguese](README.pt-BR.md#documentação).

## License

Snout is free software, under the [GNU GPL 3.0](LICENSE) or any later version: you can use, study, change and share it, and whoever distributes a changed version has to share its code too.
