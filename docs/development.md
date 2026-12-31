# Development

The `folder` example plays the part of the service with an ordinary folder, without an administrator. If Snout is installed, stop the `snout` service first, because the two use the same pipe:

```powershell
cargo run --example folder -- C:\some\folder
cargo run
```

In the development build, `SNOUT_THEME=light` or `dark` and `SNOUT_LANGUAGE=en` show the other theme and the other language without touching Windows. `SNOUT_THEME` also takes `aquatic`, `desert`, `dusk` and `night`, with the colors of the Windows 11 contrast themes, `SNOUT_SCALE=150` shows everything as on a monitor at 150%, and `SNOUT_DESKTOP` says in which folder to create the shortcuts, so as not to fill up the desktop.

The engine also works from the command line, with `index`, `search` and `watch`. `cargo run --release --bin snout-service` shows how to use each one.

## Tests

```powershell
cargo test
```

To check everything at once, there is one command. It goes through the style, the warnings and the suites of Windows and of Linux, which run at the same time:

```powershell
powershell -ExecutionPolicy Bypass -File check.ps1
```

The Linux side runs inside WSL, on a copy in the Linux disk. That Linux needs Rust, Git, rsync, the libraries in [docs/linux.md](linux.md#installing) and an account that isn't root. Without WSL, `-WindowsOnly` checks only this side, and on a computer with Linux it is `sh check.sh`. The first time takes longer, because it compiles everything.

Git can call this command before each push and refuse the push if something fails. That has to be turned on in each copy of the repository:

```powershell
git config core.hooksPath .githooks
```

A push that only brings pictures goes straight through, and so does one whose files already passed. If a file was left out of the commit, the push stops and says which one. `git push --no-verify` skips the check.

The main one is a simulation: a fake disk changes at random (creates, moves, makes hard links, deletes with the file in use, reuses records) and the engine follows along through the journal, always running late as in real life. At the end, the list, the sizes, the dates, the searches, the filters, the size limits, the four dates, the attributes, the total in the status bar and the ten sort orders have to match a direct check. Wildcards, `|`, `!`, groups, `ext:` and expressions go into searches put together at random, with up to three requirements of up to three options each, and each term has its own direct check. `SNOUT_SEEDS=1000` with `cargo test --release` makes a long run. The expression engine is also compared with the slow way of matching an expression, on thousands of them put together at random.

The same fake disk tests the service, with the conversation going through a real pipe: several windows at the same time, a faulty disk, a lost journal, a damaged index, and the service going down and coming back with the window open. It is also where the selection is put to the test: after each change, every selected item has to be the same file as before, and what only changed its name or folder has to still be there. On the window's side, thousands of random keys and clicks on a real list control check whether it knows what is selected.

The same fake disk also plays the part of the ones that have no journal: it changes at random, is reread whole and compared with the index, comes and goes while the other one stays up to date, and the result goes through the same direct check. The network is tested with two people connected to the same service: what one of them added can't appear to the other in any search, a damaged list doesn't bring down the one that was already in effect, and restarting the service loses nothing.

Reading contents is tested with real documents, in each encoding and with the text cut right at the border between two chunks, and the locked-down process is checked from the outside: it can't write, start another program or be left over after the end. The properties are read from a real photo and a real sound, by that same process, and the checksums are compared with the published values for each algorithm. The split of the search between the service and whoever opens the files is also part of the simulation: searches put together at random, with groups, `|`, `!` and ways of comparing, have to find the same when split as they would whole, or be refused.

Renaming several is tested with real files: two that swap names with each other, a queue in which each one takes the name of the next, and a file held in the middle, which has to make all the others go back. The taken name is tested on the way there and on the way back, with a file and with a folder, and in a path of more than 260 letters, checking the contents of both. In a `\\localhost` path, and with another program creating the file during the change, it was checked by hand, 300 times in each place.

`snout-cli` is tested from the outside, the whole program talking to a make-believe service about a folder created on the spot: what it writes in each format, the code it ends with, and the search that has to open the files. The change to the PATH is made in a test key, checking that the rest of the value stays as it was and that only what Snout put there comes out. The notice Windows spreads after it has no test.

A saved list is written by it and read back without the service and with one of the files already deleted, and it has to give the same answers. Dates are changed on real files, checking that only the requested ones change, and their text is read back in six regions.

The search from a browser is tested with real connections, only on this computer: what arrives malformed is refused, an outside address reads nothing, a copy that only exists in someone's network folder doesn't show up even in the count of duplicates, a file name with code in it doesn't become code on the page, with a password set nothing appears until it is typed, and without one a network folder that is in the index doesn't appear at all. Serving other devices wasn't tested, because it would open the firewall's question. Choosing the list in the open file window, the terminal that opens in the folder and pasting the copied row into a spreadsheet were also left to check by hand.

The grid goes through the same random keys and clicks, and its arithmetic is compared with the control's, because that is how the window knows which thumbnails to ask for. The thumbnails are tested with real files, and a test in a separate process checks that the icons of 240 programs don't stay in memory.

The list of recent changes also comes from the fake disk, and is compared with what someone who knew each folder by heart would tell, including after a deleted record comes to belong to another folder. Two real folders, one open and one that doesn't let anyone look inside, check that the permission asked about is the person's and not the service's.

Taking out a disk, putting it back and reading everything again also go through the fake disk, with someone who is an administrator and someone who isn't. On real disks this was checked by hand, with the service running in a terminal: without an administrator the request came back refused, and with one D: left and came back without C: being reread.

The start of the days is checked in this computer's time zone, one in every three from 1995 to 2038, against the date Windows shows, because with daylight saving time midnight may not even exist. And every date the list shows, in five regions, has to find the file itself when copied into the search.

The menus, the shortcuts, the columns, the preferences, the history, the favorites and Explorer's menu have tests of their own. The history one types and erases text with a fake clock, to check what counts as a search. The favorites one fills the list, changes names and order, damages the registry and checks that nothing was lost, not even a line written by another version. Another checks that the memory used by a large search goes back to Windows. The compiled programs are also checked, because the icon and the version information are put together byte by byte in `build.rs` and a mistake there doesn't break the build. The folders left out of searches go into the disk simulation, against a direct check of the path of each item, and the process that waits for the shortcut is opened and closed for real. The desktop shortcuts also go through their process, with another folder in place of the desktop. The hint in the search field is checked pixel by pixel on a real field, which receives clicks, keys and the mouse, because the field redraws itself on its own and has already erased the hint once. The selected text goes through the same check: the Windows blue can't appear even for an instant during the drag, and the letters can't move. The rectangle dragged in the list can't be blue either. Another test refuses a measure or a color written directly in any file that draws, outside the design rules, and the buttons, the fields and the checkboxes have their states checked: with the keyboard, with the mouse, pressed and disabled, as the case may be. In the menus, the tests check that the text stays within each line, that no icon is repeated in the same menu and that they all exist on Windows 10 and 11.

The tabs, the changed shortcuts, the folders of favorites, the suggestions and the folder limit have their logic tested apart from the window, and the folder tree also on a real control. Using each of them was checked by a script that opens Snout on an invisible desktop, with the real index: keys, clicks, the edge being dragged, full screen, the menus called with Alt and the icon on a fake taskbar, with screenshots in light, in dark and in a contrast theme. On the real taskbar the icon was checked with the mouse: the picture, its place, the menu, the click that brings the window, and the icon staying there with the window closed. The first time the picture came out blank, like that of any program opened that day, because Explorer was at 9,999 of the 10,000 drawing objects Windows allows. After restarting it, the picture appeared. To find out whether Snout was the one using them up, I opened and closed the window 20 times, added and removed the icon 15 times and ran the whole suite, and Explorer's count didn't go up. All of this has yet to be seen with a screen reader.

The real disks have a test that needs an administrator, and for that reason it is not part of the ordinary `cargo test`. It creates a virtual disk with one part in exFAT, one in FAT32 and one in NTFS, works on all three at the same time, removes each one and checks that the service didn't reread the computer's disks or leave any of them held:

```powershell
powershell -ExecutionPolicy Bypass -File tests\virtual-disk.ps1
```

With `-refs` at the end, the virtual disk is a single one, in ReFS, the way Windows 11 formats a Dev Drive. It was this test that showed that a freshly formatted disk with nothing in it was being treated as a faulty one.

The network folders were checked by hand in the installed program, with a `\\localhost` path on this same computer: joining, disappearing, a new file showing up within the next minute, renaming from the window and leaving out a folder inside. A real USB stick, with one part in exFAT and another in FAT, was also checked in the installed program: the counts matched the ones in Windows, a file created or deleted from outside appeared within 2 seconds, one renamed from outside took 15, and with the window open Windows was able to reserve the disk, which is what it needs in order to eject. It was by ejecting that USB stick that it turned out it stayed in the list. The fix was checked with it still plugged in, restarting the service, and the automatic test uses a fake device for the media that leaves with the service running. It has yet to be tested with another computer on the network and with a server that goes down in the middle of the reading. The pane, the exporting and the duplicates were seen in both themes or in both languages, and the pane also at 150%.

Access to the volume and the registration of the service, which need an administrator, pressing the global shortcut, the folder picker and the drawing of the windows are not part of the suite. Copying and moving through Explorer have tests with real files, and what involves the picker was checked by hand. So was saving a spreadsheet and a list, opening the list again and giving up on each question. Copying and moving were seen with one item, several and 3,000 at once, the same folder, repeated names, a folder into itself and Snout closed in the middle of a 6 GB copy. The administrator prompt when taking something to a protected folder, and Ctrl+Z after a copy or a shortcut, have yet to be seen. The desktop shortcuts were checked with one, six and 300 items, with Snout closed right after asking and with a folder that doesn't accept writing. The menus, the filters, the searches by size and date, the history, the favorites, renaming, deleting, cutting and the properties were checked by hand in a demo folder, with one and with several items, and the look in both themes and both languages. The star and the arrow in the field, and the buttons, the list and the checkboxes in the options, which light up under the mouse, were seen with the real mouse in both themes. So were the lines of the menus. In the menus I also checked the letters, the arrows, Enter and Esc, a menu taller than the monitor, the change of theme and of scale with the window open, and what Windows hands to a screen reader, which is the same as before. The screens were also seen at 125% and at 150%, and the pages of the installer, with the progress and the error, in a separate program that only pretended to install. The screen for organizing favorites was used only with the keyboard and the buttons, until the list was empty, and opened 25 times in a row without leaving memory behind. The options were also checked, with the real index, with the global shortcut pressed with Snout closed and minimized, and the installer updating while it was in use. With the computer restarted, on December 30, 2026, the waiting process started on its own along with Windows. The grid was checked in the same way, also with files appearing, changing and disappearing while it was open. The "Open with" box, a screen reader and thumbnails of files that are only in the cloud were not tested.

The wait for what changes on a disk was checked by hand on C: and D:, because opening a volume requires an administrator: new and deleted files timed in the real window, 5,000 created in a row, and the two disks let go when the last window closes. The simulated disks cover the rest. Ejecting an external disk with this version hasn't been tried yet. What the tests check is that such a disk isn't chosen to stay open.

The version with the three programs went in over the previous one on December 29, 2026, silently, and what the person had chosen was still there. The other parts of the installation were checked by hand a day earlier, through the window and silently: installing, updating with the service running, removing with the search open without leaving a folder, a shortcut or a registry entry, and bringing down the service to see Windows start it again in 5 seconds. Answering "No" to the administrator prompt, which the Windows here is set up not to show, wasn't tested, and neither was a monitor with another scale. Access to the volume is checked by a comparison program, with Everything open. In an administrator terminal:

```powershell
cargo run --release --bin snout-service -- index C:\index.snout C D
cargo run --release --example compare -- all C:\index.snout
```

It checks item by item, creates and deletes files in a test folder next to the index and compares the index that was kept up to date with a new reading of the disk. When the two programs disagree, Windows itself decides. With `searches` in place of `all` it checks only the searches. The 55 on the list and another 43, with expressions, groups, ways of comparing, `child:`, `parent:`, depth and counts, found the same items in both, with three exceptions. The largest is the items that Everything still showed and no longer existed. Another is sizes and dates it hadn't updated: about a hundred files that to it were empty have on disk the size Snout says. The last is the types, because the lists of extensions aren't the same, and to it a `.ts` source file is a video. The searches by attribute and by creation date weren't compared, because it didn't answer the first of them within 10 seconds.
