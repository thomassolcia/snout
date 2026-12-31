# Memory and speed

Measured on December 28 and 29, 2026, with C: and D: in NTFS, next to Everything 1.5.0.1427b (Ryzen 7 9800X3D, 32 GB). In both cases the figure adds up the service and the window. Snout's numbers are for 750,000 to 817,000 items. Everything's are from two different moments: 90.4 MB shortly after installing it, with 725,000 items, and 168.6 MB a day later, without restarting, with 933,000 in its list.

| Memory | Snout | Everything |
|---|---|---|
| Private, with the window open | 6.3 to 8.1 MB | 90.4 to 168.6 MB |
| Private, with the grid full of pictures | 10.7 MB | not measured |
| Private, with the window closed | 1.7 to 3.3 MB | not measured |
| Private, added by a global shortcut | 1.3 to 1.5 MB | not measured |
| Private, added by the tray icon | 1.8 MB | not measured |
| Working set, with the window open | 36 to 57 MB | 132.2 to 215.8 MB |

The working set varies because it includes the pages of the index that Windows left in memory, and it takes them out when it needs to.

The grid costs a little more. On a 1920x1080 monitor, with the window maximized and scrolling through thousands of pictures, it went from 4.5 to 13.6 MB at the worst moment. Back in the list, 1 to 5 MB stay there until it closes: they are the parts of Windows that read photos, videos and PDFs.

Two other situations use more. Sorting everything by anything other than the name needs a separate list, of about 3 MB, which goes away when you return to the name or close the window. With everything selected in that order and the disk changing, the total reached 10.7 MB. And opening "More Windows options" adds about 5 MB to the window, or 8 with 900 files selected. Part of that, up to 3 MB, stays there until it closes. The history and the favorites weigh almost nothing, because they are read from the registry on the spot: opening the menu of either one, full, more than a thousand times added at most 0.2 MB to the window.

From the typed text to the list changing on screen it took 6 to 18 ms with that number of items, and there is a newer measurement below. Inverting the selection over the whole list and seeing the total in the status bar took 2 to 20 ms. Inside the service, searching by size or date takes about 3 ms (5.6 with 1.2 million items), with wildcards 2 to 10 ms, filtering by type 5 ms, sorting everything by type or extension 17 ms, by attributes 41 ms, and by folder, size or date 59 to 71 ms. A change on an external disk appears on its own in about a second, and one on a disk inside the computer much sooner, as shown below. When idle, Snout uses almost no processor time. On disk, the window is 1.9 MB, the service 1.4, `snout-cli` 1.5 and the index about 25, of which 7 are the creation and access dates, the attributes and the last change. The index is a mapped file, so what isn't being read doesn't need to stay in memory, and the service's private memory didn't change. The installer, with all three programs inside, is 5.1 MB.

The engine alone, compared with Everything on December 29:

| | Snout | Everything |
|---|---|---|
| Items | 817,218 | 933,197 |
| Search by name | 2.5 to 2.8 ms | 1.7 to 3.1 ms |
| Regular expression | 7.1 to 8.0 ms | 13 to 42 ms |
| Sorting all the items | 61 to 75 ms | lists kept ready |

Everything's extra items no longer exist on disk: in each search, Windows found none of the ones only it listed. They are build folders that were deleted whole and that it still shows. In the first comparison, item by item and with 710,000 of them, the difference was 3,007, for the same reason. Apart from that the two lists were the same, and in the folder dates on which the two disagreed Windows confirmed Snout in 118 out of 120.

Search by path changed after that and was measured on December 30, with 1.2 million items in both programs. The counts matched, apart from a few files that changed during the measuring. The times are medians:

| Search | Snout | Everything |
|---|---|---|
| `src\` | 4.4 ms | 4.0 ms |
| `c:\users\` | 4.5 ms | 2.7 ms |
| `windows\system32\` | 4.3 ms | 8.0 to 8.4 ms |
| `src\main` | 5.5 ms | 5.0 to 5.3 ms |
| `path:node` | 5.9 ms | 11.3 ms |
| `path:system32 dll` | 6.1 ms | 4.2 ms |
| `src\*.rs` | 7.4 ms | 20.8 ms |

Before, Snout took 8 to 12 ms in all of them, because it read the names twice: once to know which folders would do and again for the items. Now it reads them only once, without using more memory. Everything climbs from folder to folder starting at each item, so it does better when it finds a match early and worse when it has to compare many names. A path inside a choice, such as `src\|photo`, is still checked item by item and takes about 12 ms.

Typing was measured on December 31, with 1.2 million items, from the key to the list drawn on screen. The times are the medians of each letter in five words, typed seven times:

| Letter | Before | Now |
|---|---|---|
| The first | 18 to 24 ms | 12 to 15 ms |
| The next ones | 10 to 17 ms | 9 to 12 ms |
| The next ones, with a few thousand items left | 14 ms | 4 to 6 ms |

Everything takes 2 to 3 ms. Before, the service spent almost as long adding up the space the results take as it did searching, and each letter read all the names again. Now the sum goes over the folders only once, and when the previous letter left few items, the next one looks only at them.

A file created or deleted on a disk inside the computer appeared in the list, or left it, in 6 ms, against 5 ms in Everything and 412 ms before. That is the median of 28 changes made on December 31, about one a second, and all of them took between 6 and 9 ms. Waiting for the disk costs the service 0.1 MB. With the window idle and all the items in the list, the two programs together used 0.03 to 0.13 s of processor time in 22 seconds, depending on how much the disk was changing. Creating 5,000 files in a row with a window open took 0.23 s of the service. The worst case is a program that never stops writing to a file in the list: with 20 writes a second, the service used 9% of one core.

In searches by size and date Everything is faster, at 0.4 to 2.6 ms, because it keeps lists ready in those orders and Snout doesn't. In 14 searches of that kind, the counts that differed came from files that no longer existed or from sizes and dates Everything hadn't updated yet. The only exception was a file dated 1601, which is how Windows shows a file without a date. Snout leaves those out of any search by date.

During a full reading or while a new index is being written, which also happens when a disk arrives or leaves, the service's memory goes up to 75 to 100 MB for about a second and comes back down. With 1.2 million items it reached 152 MB.
