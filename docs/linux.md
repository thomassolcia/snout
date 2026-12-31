# Snout on Linux

There are three programs: the service, which keeps the index up to date, the window, and `snout-cli`, which searches from the terminal.

![The Snout window on Linux, with the menu of a file open](linux-window.png)

```
$ snout-cli -path /usr ext:service ssh
/usr/lib/systemd/user/ssh-agent.service
/usr/lib/systemd/user/graphical-session-pre.target.wants/ssh-agent.service
```

The search language is [the same as on Windows](search.md), with `/` in place of `\`. A folder written in full, from the first slash to the last, stands only for itself: `/home/ana/Photos/ beach` searches in there, and `Photos/ beach` in every folder whose name ends that way. `snout-cli -help` shows the options.

## Installing

There is no package ready to download yet. To make one you need stable Rust and, on Ubuntu or Debian, this:

```bash
sudo apt install build-essential pkg-config dpkg-dev libfreetype-dev libharfbuzz-dev libfontconfig-dev libpng-dev libxkbcommon-dev
sh package.sh
```

Two files come out, one of 1.7 MB and another of 3.2. The `.deb` is for Ubuntu, Debian, Mint and the like:

```bash
sudo apt install ./snout_0.1.0_amd64.deb
```

The `.tar.gz` is for the others, as long as they use systemd. It comes with an `install.sh`, which also updates and removes:

```bash
sudo sh install.sh
sudo sh install.sh remove
```

The service starts reading the disks right away, and in a few seconds Snout is in the applications menu. The package works on the system it was made on and on newer ones. Made on Ubuntu 22.04, it opens on any Linux from 2022 onwards.

![Snout opened from the GNOME menu, with its icon in the bar](linux-gnome.png)

`sudo apt remove snout` takes the program out and leaves the index and the list of what changed, in `/var/lib/snout`, as is customary on Debian. `sudo apt purge snout` removes both, and so does `install.sh remove`, for whoever installed from the `.tar.gz`. What each person chose in the window is in their own folder, in `~/.config/snout`, until they delete it themselves.

## How it works

The index, the search and the conversation with whoever is asking are the same code as on Windows, explained in [How it works](how-it-works.md). What changes is where the files come from.

Linux has no single table like the one in NTFS, so the service opens folder after folder, with several readings at the same time. There is also no journal that survives turning the computer off. The system reports what changes on a whole disk, through a feature called `fanotify`, but only while someone is listening. So when the computer is turned on the service already answers with the old index, and meanwhile compares everything with the disk. This same notice is what makes a new file show up at once in the open window. An ordinary account only gets what is in a folder it can open.

As on Windows, a notice only says where to look, and what goes into the index is what the disk answers at that moment. On a FAT32 USB stick that isn't enough: to the stick, `photo` and `Photo` are the same name, and the notice brings the name the way someone typed it. On disks like that the service checks in the folder how the name is written.

Real disks, USB sticks and the temporary folder go in. What stays out is what the system makes up, such as `/proc`, network folders, snap packages and whatever already appears somewhere else because it is mounted twice. File > Disks in the search shows the ones that went in.

From there you can also take a whole disk out of the index, put it back and have all of them read again, as [on Windows](features.md#options). There is a single index for all the accounts, so what changes there changes for everyone, and only an administrator can do it. The system itself asks for the password, through `pkexec`. Where there is nothing to ask for it, Snout copies the command to paste into a terminal, which is this one:

```bash
sudo /usr/lib/snout/snout-service leave-out /media/ana/HD
```

`take-in` puts it back, `rebuild` reads everything again and `disks` shows the list. The choice is kept in `/var/lib/snout/left-out`, by the number the disk got when it was formatted, so it also holds when the disk is plugged in again at another folder.

The service runs as an administrator, and of what an administrator can do it keeps only four things: entering any folder, not changing the access date of what it reads, receiving the notices from the disk, and looking at a folder as another account would. The conversation goes through a socket in `/run/snout`, which doesn't exist for another machine. The index and the list of what changed can only be read by the administrator.

### What each account sees

The search only shows what the person would find by opening the folders one by one. If they can't list a folder or pass through it, nothing in it appears, in any kind of search: not by name, not with `child:`, not among the `repeated:`. The closed folder itself stays in the list, because whoever can open the one above already sees its name. The administrator sees everything.

The index only notes which folders aren't open to everyone, and there are usually few of them. Whether an account can open each one is decided by Linux itself: a part of the service starts acting as that account, with its groups, and tries. So groups and permissions given to a single person count too, and a folder that is closed or changes owner disappears from the list of those who can no longer open it. Asking costs about 1 ms, once per window and again when one of those folders changes. With 20,000 closed folders it was 55 ms.

What is in the Trash doesn't appear for anyone, not even the administrator. The Trash folder does appear, and what is in it can be seen in the file manager. This goes for each person's Trash and for the one on other disks and USB sticks.

### The window

It paints every pixel and talks directly to the window system, as on Windows. The measures, the colors and the texts are the same, and come from the same files ([design](design.md)). What changes is the part that talks to the system: `src/bin/snout/linux`.

Linux has two window systems, Wayland, in current ones, and X11, the previous one. Snout uses whichever is running. The letters are drawn by FreeType and HarfBuzz, which every Linux with a graphical desktop already has, the images are read by libpng, which FreeType itself needs, and the keyboard layout comes from xkbcommon. Beyond that there is no library at all.

This was decided with two prototypes, one with its own drawing and the other with GTK 4, GNOME's window library, measured in the same way:

| | Own drawing | GTK 4 |
|---|---|---|
| Memory of its own, on opening | 0.9 MB | 20 MB |
| Memory of its own, after use | 1.0 MB | 29 MB |
| From the command to the window showing its contents | 12 ms | 88 ms |
| From the key to the result drawn | 9 ms | 25 to 28 ms |
| Processor time to scroll, search, filter and sort | 120 ms | 1,170 ms |

The price is having to do here what GTK already brings: menus, copy and paste, screen reader and X11. The finished window, with the menus and everything else, uses the same as the prototype:

| | Wayland | X11 |
|---|---|---|
| Memory of its own | 1.0 MB | 1.1 to 1.3 MB |
| The drawing of the window, which the system also uses | 1.4 to 2.8 MB | 1.4 MB |
| Everything it takes up, with its share of the libraries | up to 7.5 MB | 6.2 MB |
| From the command to the window showing its contents | 13 ms | 15 ms |
| From the key to the result drawn | 10 ms | 10 ms |

People who can't see the screen use the window through the system's screen reader, such as Orca. It says the name of each part, what is chosen, the total of each search when the person stops typing, and the file the arrows choose without the cursor leaving the field. The reader can also write in the field and activate anything. This whole conversation only exists when a reader is running: without one the window doesn't even open the connection, and the memory stays the same. With Orca reading, it goes from 0.9 to 1.2 MB.

The [tabs](features.md#tabs-and-windows), the [folder pane](features.md#folder-pane), the [Options](features.md#options), the screen that organizes the [favorites](features.md#favorites), [the columns with what each file says about itself](features.md#what-a-file-says-about-itself), [exporting the list](features.md#exporting-the-list) and [changing the shortcuts](features.md#keyboard-shortcuts) are the same as on Windows, with the same keys. The folder pane starts with the person's home folder, and the disks only come after it. Each window is a process, so closing one never affects another, and what you change in one applies to the others as soon as they come to the front. Three tabs and the open pane take the window's own memory to 1.1 MB.

![Three tabs, the folder pane open and the search limited to a folder](linux-folders.png)

Deleting sends to the Trash that the other Linux programs also use, so the file manager shows what went there and puts it back in place. On a USB stick the Trash is on the stick itself. If the disk doesn't have one this account can use, or if the item is already in it, Snout offers to delete for good, and deleting for good always asks first. A folder with another disk mounted inside isn't deleted, because what is on that disk would go with it.

The name is changed right in the list, with F2, and never goes over an item that already exists. While someone is typing the list doesn't move. With several items, F2 opens the same screen as on Windows, with the before and after of each one and the same parts in the template ([Renaming several](features.md#renaming-several)). As there, either all of them change their name or none does.

"Copy to" and "Move to" ask for the folder in the desktop's own dialog, GNOME's or KDE's. On a desktop that has none, Snout asks you to type the path. When there is already an item with the same name at the destination, it asks whether to keep both or replace it, and what is replaced goes to the Trash. Between two disks, moving is copying and only then deleting, and the original only goes when the copy is complete. The progress appears in the status bar. Closing the window in the middle leaves nothing half done: it disappears, and the program finishes what it started.

"Open with" first shows the programs that know that type of file, with the usual one in front, and then the others. "Change dates" sets the modification and last opened dates. The creation date appears in the list, but on Linux no program can change it.

Ctrl+J, or the end of the Search menu, shows [what changed last](#what-changed-last).

Dragging an item by its name, or by any part of a row that was already chosen, takes the files to another program. Dragging from anywhere else draws the rectangle, which chooses what it touches. With Shift it adds to what was already chosen, and with Ctrl it inverts. A drag always offers a copy. For moving there are "Move to" and cutting, where you can't make a mistake by letting go of the mouse in the wrong place.

Search > Folders left out has the folders you don't want to see in the results. They stay on the disk and in the index, so taking one off the list brings it back right away. `snout-cli` follows the same list, and with `-all` shows everything. Here capitals count, and a symbolic link to a folder stands for the real folder.

The list also turns into a grid of thumbnails, in three sizes, and the pane next to it shows the picture, the first page of the PDF, a frame of the video or the beginning of the text of the chosen file.

![The grid of thumbnails with the preview pane open](linux-grid.png)

Snout doesn't know how to open JPEGs or videos. It uses the thumbnail folder that Linux programs already share, in `~/.cache/thumbnails`: the one the file manager made works for Snout, and the one Snout makes works for the others. When there isn't one ready, it calls the program the system registered for that type of file. A file downloaded from the internet may have been made to trick whoever opens it, so that program always runs shut in a box, with bubblewrap: no network, none of the person's files, and 10 seconds to finish. The box costs 5 to 11 ms per picture.

What you copy on Linux stays with the program that copied it, and not with the system. If the window is closed after copying, a 0.8 MB piece of Snout stays running, with no window, until another program copies something.

With thumbnails on screen, the window's own memory goes from 0.9 to 1.3 MB with the medium ones and up to 2.3 with the huge ones. Going from file to file with the pane open it stayed at 1.9, with peaks of 4.9 while a picture is being read, and it returns to 0.9 in the list.

Snout counts how many times it has opened each item, for the "Times opened" and "Last opened" columns and for searches such as `daterun:today`. The count is kept in `~/.config/snout/opened`, which only that person can read, and in the Search menu, under History, you can reset it or stop counting.

### Saved lists

[Everything's lists](features.md#saved-lists) open with Ctrl+O or with `snout -filelist drive.efu`, both the ones made here, with `/`, and the ones that came from Windows, with `C:\`. The file is read, and the searches answered, by `snout-cli`, started by that window, at 0.4 MB. The list's index is kept in `~/.cache/snout` and disappears when the window closes.

### What is inside the files

`content:"tax return"` and the properties, such as `width:>1920` or `artist:coltrane`, work [as on Windows](features.md#text-inside-files), in the window and in `snout-cli`. The service opens no files. The reading is done by a separate process, with the permissions of whoever searched and the lowest priority, and it ends when the reading does.

On Windows it is the system itself that knows each format. On Linux there is nothing like that to count on, so Snout reads almost everything on its own:

| | What is read |
|---|---|
| Text | any text file, Word, Excel, PowerPoint and LibreOffice documents, EPUB books, RTF and email |
| Pictures | JPEG, PNG, GIF, WebP, BMP, TIFF, HEIC and AVIF, with what the camera noted |
| Sounds and videos | MP3, FLAC, Ogg, Opus, WAV, AIFF, M4A, MP4, MOV, MKV, WebM and AVI |
| PDF | the text, the title, the author and the number of pages, through `pdftotext` and `pdfinfo` |

Those two programs come from `poppler-utils`, which the `.deb` asks to have installed along with it. They run in the same closed box as the thumbnails. Without them, or without bubblewrap, PDFs are counted among the files that couldn't be read, in the status bar.

### What changed last

The list is the same as [on Windows](features.md#recent-changes), with the same field and the same keys. What changes is where it comes from. NTFS keeps this past by itself, and on Linux it is the service that writes it down, with what it already receives from the system to keep the index up to date.

It remembers up to 1,250 changes, of which the screen shows the newest thousand. At most 250 are from folders that programs touch all the time, so that a growing log doesn't take the place of what the person did. When the service is turned off, it saves everything in `/var/lib/snout/latest.snout`, which only the administrator can read. What happened with the service turned off doesn't appear, and if the computer is forced off, what changed since it was turned on is lost.

What lasted less than a minute, the files a program just saved again and what happens inside the Trash don't go in. Unless you check the box, `/usr`, `/var`, `/etc`, `/tmp`, `/opt`, `/boot` and `/snap` are also left out, and so is everything hidden, with a name that starts with a dot.

Each account only sees what happened in the folders it can open, and Linux is the one that checks that, when the list is requested. When a folder is deleted, what the service knew about its inside is forgotten, because another one with the same name may belong to another person.

### The shortcut and the icon

In View > Window you can choose a shortcut that opens Snout from anywhere, even when it is closed, and turn on the tray icon, "Icon near the clock". If there is already a window open, it comes to the front instead of opening another.

On Linux each desktop handles a key like that in its own way, and Snout follows each one's:

| | Who keeps the key | Who waits for it |
|---|---|---|
| GNOME | GNOME itself, and it appears in Settings | nobody |
| KDE on Wayland | KDE, after asking on a screen of its own | a Snout process |
| X11, on any desktop | Snout | a Snout process |
| sway and others without this part | you, in a shortcut for `snout --call` | nobody |

On sway, the line in the configuration file is `bindsym Ctrl+Alt+s exec snout --call`.

The process that waits has no window and takes up 0.4 MB of its own, or 1.1 to 2.3 MB with its share of the libraries. It is also the one that shows the icon, and it only exists for those who turned on one of the two. If you use neither, nothing is left running once the window is closed.

Closing the window ends its process, as on Windows. If you'd rather find it as it was, with its tabs and its search, turn on "Closing keeps the window in the icon": the X then only hides the last window, and it comes back through the icon, through the shortcut or by opening Snout again. Hidden, it stays at about 1 MB and does nothing. The option is only available if you have the icon. If at that moment the icon isn't on screen, the X really closes, because there would be no way to bring the window back, and for the same reason it closes if the icon disappears later. File > Exit always closes.

### From a browser

File > Search from a browser turns on [the same page as on Windows](features.md#from-a-browser), at `http://127.0.0.1:8321/`. It is off by default. The answers come from a process in your own account, at 0.4 MB when idle and up to 0.7 after many pages, which starts along with the session. Two accounts on the same computer need different ports.

Without a password, only the account itself is served. On Linux it is possible to know whose program is asking, and answering another account would show it the names in the folders this one keeps closed. With the option of serving the network, the password applies to everyone, including from here. `~/.config/snout/web` keeps only the result of the calculation made with it, and the password can't be recovered from there.

## Measurements

On December 30, 2026, on Ubuntu 26.04 inside Windows (WSL 2, on a Ryzen 7 9800X3D), with 1,038,182 items. Almost all of them are empty files with the names, sizes and dates of a Windows computer in use, so that the figures are comparable to [the ones there](measurements.md). On a computer with only Linux the disk times will be different.

| | |
|---|---|
| Private memory, idle | 1.5 to 1.7 MB, plus 0.2 to 0.3 with the recent changes |
| Private memory, right after 300,000 files changed | 31 MB, and in less than 2 minutes 1.6 |
| Index, which Linux takes out of memory when it needs to | 31 to 34 MB |
| Reading everything from scratch | 1.5 to 2.6 s, or 13 s with nothing in memory |
| Comparing everything on startup | about 2 s |
| Search, inside the service | 3 to 6 ms |
| Search, from the command to the answer | 7 to 10 ms |
| From a letter typed to the service's answer | 5 to 7 ms, or 1 to 4 with a few thousand items left |
| A new file appearing in the list | 2 ms, or up to 1 s on a disk that gives no notices |
| The same search by name with `find` | 1.6 s |
| Size of the programs | 1.7 MB for the service, 2.0 MB for `snout-cli` and 2.9 MB for the window |

The line about typing is from December 31, with 893,996 items on a disk made the same way. The one about new files is from the same day, with 141 thousand items: the median of 36 files created and deleted, and none took more than 3.1 ms. Neither includes drawing the list. The version from the day before took 6 to 8 ms per letter, however many items were left. Before the immediate warning, the window only asked once a second, and a new file took half a second on average. With a program creating and deleting files nonstop and the window open, the service and the window went from 1.4 to 1.8% of a core to 3.7 to 5.0%. With the disk quiet it stayed at zero.

During the full reading, the service and the system together reached 124 MB for a few seconds.

On that same disk, Snout's list and the one from `find` were the same, item by item, including the type, the size and the date. The only differences were two logs that the system keeps open. They were also the same after six programs created, renamed, moved and deleted files at the same time for 20 seconds, with the service brought down in the middle.

## Limits

What Snout does on Windows it does here, except for this:

- Network folders don't go into the search, not even chosen one by one.
- There is no "Search here" in the file manager's right-click menu, because each one has its own way of accepting that.
- A search given on the command line, such as `snout beach`, always opens another window, even with `-new-tab`.
- On Wayland no program can put itself always in front of the others, so that line is grayed out. The same choice is usually in the menu that opens with the right button on the window title. On X11 it works.
- "Clear the search on close or minimize" doesn't notice when it is the system's title bar that minimizes, because on Wayland the program isn't told. On GNOME the bar is Snout's own, and it works.

On the screen for renaming several, `<` and `>` mark the parts of the template, so you can't put one of them in a name, although Linux accepts it. When changing a single name, you can. And a folder whose name isn't text, like the ones that come from old systems, can't be left out of searches.

It also doesn't write in languages that build a letter from several keys in a small separate window, such as Chinese and Japanese, and right-to-left text mixed with ours can come out in the wrong order.

Thumbnails depend on the programs the system has. A type that none of them knows keeps its symbol, and without bubblewrap only the ones that were already made appear. In the pane, a PDF shows only its first page, and a video doesn't say how long it is.

In the old Office documents (`.doc`, `.xls`, `.ppt`) and in Outlook messages (`.msg`), the text is looked for without understanding the format. What appears in the list really has the text, but some that have it may be missing. WMA, WMV, FLV, MPEG-TS, SVG and JPEG XL don't tell their properties, and `prop:` only knows the Windows names that Snout knows how to read.

The icon needs a bar that shows icons. KDE's and Ubuntu's do; plain GNOME only with the AppIndicator extension. In sway's bar the click works, but the right-click menu doesn't appear, because the bar doesn't draw the menu of any program.

With the screen reader, moving the mouse over the window doesn't make it read what is underneath, because on Wayland a program doesn't know where on the screen it is. With the keyboard, everything is read.

Beyond the window, the [Windows limits](limits.md) apply, plus these:

- It needs Linux 5.9 or newer.
- The size and the number of items of a folder count everything in it, including what is in a folder closed to whoever is asking. Only the numbers, never the names.
- A list that is already on screen shows what it was showing until it is redone, which takes a moment after a folder is closed.
- An exFAT disk doesn't tell what changes. The service compares it again when someone searches, every 45 seconds at most, and what changes on it doesn't go into the recent changes. The same goes for other file systems that give no notices, and the service's log says which ones they are.
- Before Linux 5.17 the system reports a rename as two separate things, and in the recent changes it appears as one deleted and one created.
- On a disk that doesn't keep the creation date, what changed is forgotten when the service is turned off.
- A file with two names (a hard link) appears once for each one. When it changes through one of the names, the other keeps the previous size and date until someone touches it or the service starts again.
- The size of a file that a program keeps open, such as a log, is only corrected when it is closed. Receiving a notice for each write would solve it, but I measured it, and each write by any program on the computer would go from 0.6 to 1.3 microseconds.
- A lot of things created at once take a while to appear: with 941,000 files created in 67 seconds, the service took another half minute to catch up.

## Development

The libraries the window needs are the ones listed in [Installing](#installing). The service needs an administrator, and the rest doesn't:

```bash
cargo build --release
sudo target/release/snout-service serve /var/lib/snout
target/release/snout-cli photo
target/release/snout
```

`assets/linux/snout.service` is the file systemd uses to start the service along with the computer. It expects the program in `/usr/lib/snout`.

```bash
cargo test
```

The main one is still the simulation: a fake disk changes in the middle of the reading and the comparisons, and at the end the index has to be equal to it. `SEEDS=1-5000 cargo test --release linux::` makes a long run. `snout-cli` is tested from the outside, on real files. The tests with the system's notices and with several accounts need an administrator, so they run separately, one at a time:

```bash
CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUNNER=sudo cargo test --test linux -- --ignored
```

The whole window is tested with no screen at all: the tests send keys and clicks and look at what it did, in `src/bin/snout/linux/window/tests.rs`. To see it for real without opening anything in front of whoever is working, `examples/measure-window.sh` opens a screen that only exists in memory, uses Snout with a pretend mouse and keyboard, takes screenshots and measures:

```bash
cargo build --release --bin snout --example mouse
bash examples/measure-window.sh target/release /tmp/screenshots
```

On screens like that, the window was checked in the window managers of GNOME (Mutter) and KDE (KWin), on sway, on Weston and on X11 with Openbox: opening, searching, menus and submenus, copying and pasting with other programs, moving, pulling the edges, maximizing, hiding, full screen, columns, light and dark themes and a screen at 150%. What is missing is a computer with only Linux, with a real monitor and mouse.

The shortcut was checked on GNOME Shell 50, on KWin 6.6 with KDE's portal, on sway and on X11: choosing, changing, giving up, having none, opening with everything closed and bringing the window from behind another. The icon was checked in the GNOME bar, with Ubuntu's extension, and in sway's. It has yet to be seen in the KDE bar, which didn't run here.

The package is made and opened by a test, which checks each file, its permissions and its owner, and installs, updates and removes the `.tar.gz` in a separate folder. By hand, a `.deb` made on Ubuntu 22.04 was installed on it and on 26.04, with `apt`. On 26.04 it was also updated with the window and the icon open, updated with the service turned off on purpose, which stayed off, removed with the icon running, and purged without leaving a file. The 22.04 one was only a folder with the system inside, so there the window opened and searched, but the service wasn't started. The `.tar.gz` wasn't tried outside Ubuntu.

What each account sees was checked with the service started by systemd. On a computer with 136,000 items, the administrator, a person and an account with nothing asked for the whole list, and it was the same, item by item, as the one from `find` run by each of them.

The file functions were checked on screens like those. On sway, one file and then three were dragged to windows made in GTK, which received the right paths. On X11 it was one. The folder question was checked with KDE's dialog, for copying and for leaving a folder out. GNOME's, and dragging into each desktop's file manager, are still missing.

The tabs, the folder pane, the Options, the favorites, the columns, the disks screen, the saved lists and the search from a browser were checked on sway, and keeping the window in the icon, there and on X11. A real disk left the index and came back with the service running. Three things were not seen. The Ubuntu used in the tests doesn't have the screen that asks for the administrator's password, so the request was checked with a fake program in place of `pkexec`. The page wasn't opened from another device or in a browser on Linux itself. And it didn't start along with a real session, only with the file that tells it to start in the right place.

The Trash was checked with `gio`, GNOME's tool, which listed and restored what Snout deleted, and with three separate disks: one in ext4, one in FAT32 and one on which the account couldn't create the Trash.

The thumbnails were checked with JPEG, PNG, WebP, GIF, SVG, PDF and a WebM video, and with a damaged photo, which keeps its symbol. The name Snout gives each one was compared with the one GNOME's GLib would give. A test runs a program inside the box and checks that it sees neither the person's folder nor the network.

The reading of the properties was checked with samples of each format in the table made by other programs, and the PDF one, inside the box. What changed last is tested with random histories, in which the service goes down and comes back in the middle, and with the real service. On the virtual screen I saw the field, the list with the thousand changes, a folder closed to the account, and the list coming back after the service was restarted. What I didn't see was a file manager showing the item from it, because that screen had none, and a system older than Linux 5.17.

The screen reader was checked with Orca 50, by reading in its log what each key made it say, and with the library that accessibility programs use. Nobody who depends on a reader has used Snout yet.

Disks in ext4, btrfs (with a subvolume), xfs, FAT32 and exFAT were checked by hand, plugged in and ejected with the service running, and so was the service started by systemd. The disks were files mounted as disks. The service has yet to be tested on a computer with only Linux, with a real USB stick, on another distribution and with a kernel older than 6.18.
