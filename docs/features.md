# What Snout does

Every feature, and why it works the way it does. What you can type in the search field is in [The search language](search.md), the keys are in [Keyboard shortcuts](shortcuts.md), and what doesn't work well yet is in [Known limits](limits.md).

## Help

F1 shows the most common examples, grouped by what you want to do. Clicking one of them runs the search, and Ctrl+Z brings back what you had typed.

![The help screen, with the examples in groups](help.png)

## Filters, sorting and menus

The bar below the search field narrows the list to one type of item: folders, documents, pictures, videos, audio, archives, programs or code. The type comes from the extension, and the list of extensions is in `src/kind.rs`. The list can be sorted by name, folder, type, extension, size, attributes or any of the four dates, from the column title or from the menu. Every column except the name can be hidden, and the ones for creation, last access, last change and attributes start out that way.

The status bar adds up the size of everything the search found. If a folder and a file inside it are both in the list, the file is counted only once. It is the sum of the sizes, not the space taken on disk: a OneDrive file that hasn't been downloaded yet counts at its full size.

![The right-click menu on a file](context-menu.png)

The right-click menu has the everyday actions. Renaming happens right in the list, and deleting goes through Explorer to the Recycle Bin, with the usual Ctrl+Z and warnings. Explorer's full menu, with everything other programs hang on it, is under "More Windows options". It is only built when someone opens it, because it loads parts of those programs into the window.

Inside a text field the menu is Snout's too: undo, cut, copy, paste, delete and select all. The Windows one also had the Unicode control characters and the reading direction, and those are gone. Pasting text that contains those characters still works.

"Copy to" and "Move to" ask for a folder and take the items there, one or many, from anywhere. A separate process does the asking and the copying. It starts at that moment and goes away when it finishes. Done inside the window, a copy left almost 3 MB behind that were only freed when it closed. This also means you can close Snout in the middle of a large copy. The progress and the questions about repeated names are Explorer's.

"Change dates…", in the File menu, sets when an item was modified, created and last opened, for one item or several at once. Whatever is left blank doesn't change. It is kept out of the right-click menu on purpose: it is rarely needed, and Explorer's Ctrl+Z doesn't undo it, as the screen itself warns.

"Copy other details" puts on the clipboard the folder of each item, only once even if several are in it, the name without the extension, or the whole row, with the column titles, ready to paste into a spreadsheet. "Open terminal here" opens Windows Terminal in the item's folder, or PowerShell if it isn't installed. Both are called by their full path, because given only a name Windows looks first in the open folder, and a program someone left there would run in their place.

"Create desktop shortcut" puts a shortcut on the desktop for each selected item, with the name Explorer would give it. The status bar says when they are ready, because the desktop is usually behind the windows, and with more than 15 items Snout asks first. They also come from the separate process: made inside the window, a single shortcut already left 1.5 MB in it.

The window remembers its size, position, columns, sort order and whether it was showing a list or a grid. It doesn't remember the filter: if it opened with files already hidden, it would be easy to think something had disappeared.

## Wildcards, extensions, "or" and "not"

![Contracts, invoices and receipts, without the Word files](wildcards.png)

`*.jpg`, `ext:pdf;docx`, `photo|video` and `!backup` follow Everything, so that people coming from it have nothing to relearn. The `|` binds tighter than the space: `beach photo|video` asks for beach, plus either of the other two. With `*` or `?` the term stands for the whole name, because otherwise `*.jpg` would also find `beach.jpg.txt`.

The `*` doesn't cross folders. `photos\*.jpg` finds what is directly in `photos`, and `photos\ *.jpg`, with the space, also what is deeper. The `**` does cross them: `c:\projects\**\notes.txt` finds that file at any level. The `!` only counts at the start of a word, so `hi!` is still a name, and inside quotes it is a letter like any other.

In one respect Snout is different on purpose. Someone who types `photo|` or `photo !` hasn't finished the sentence, and until the next word arrives the list keeps showing `photo`. Everything would show all the files in one case and none in the other.

## How a term is compared

Capitals and accents make no difference, and a term can be in any part of the name. A word with `:` in front changes that for that term only: `case:Photo`, `diacritics:café`, `wholeword:port`, which doesn't find `airport`, or `startwith:` and `endwith:`. They can be combined, as in `file:case:Photo`, and they apply to a whole group in `case:<Photo Beach>`. With `no` in front, they turn the thing off. They are the same words as in Everything, and each one also has a Portuguese name.

The "Compare names" submenu, in Search, turns on the five most common ones for the whole search, almost all with Everything's keys. What is on belongs to the tab, like the filter: one tab can read the field as a regular expression while the one beside it matches case, and each stays as it was when you switch tabs or reopen a closed one. A new tab or window starts out like the one that was in front, and Snout, when opened again, like the last one that was closed. A comparison setting left on by mistake would hide files without saying why, so the status bar shows the ones in effect.

A search that comes ready-made inherits none of this. A favorite keeps in its own text whatever was on, and an example from the help screen or a search opened from outside always finds the same things. If you pick a folder in the folder pane while the field is being read as a regular expression, you don't lose the expression either: it is now spelled out, with `regex:` and quotes, and the folder goes next to it.

## Regular expressions

`regex:^img_\d+\.jpg$`, or `expressão:` in Portuguese, searches with a regular expression, which runs until the next space. The `|` and the parentheses belong to it, and quotes allow a space in the middle. With nothing else, it ignores capitals and accents, like the rest of the search, and matches a piece of the name: for the whole name, use `^` at the start and `$` at the end. With `\\` or `:` in it, it looks at the whole path, as in `regex:^c:\\users\\.*\.log$`.

The engine is Snout's own. The common libraries try one path at a time and go back when it doesn't work out, and a short expression such as `(a+)+b` can take years on a long name. The service answers any user of the computer from the system account, so that would be an easy way to hang it. Here all the paths are followed at the same time and each letter is read once: over the whole list, an expression on the name takes 3 to 8 ms, and one on the path, 19 to 36. The price is that there are no backreferences (`\1`) and no lookaround (`(?=`), which don't fit this way of searching. An expression built to use too much finds nothing.

## By place and by what a folder holds

`child:*.rs` finds the folders that have such a file, `empty:` the ones that have nothing, `childcount:>1000` the overcrowded ones, `parent:c:\photos` only what is directly in a folder and `full-path-len:>259` the paths many programs can't open. None of this is kept in the index. When a search asks for it, the service goes once around the folders, counts, and throws the counts away at the end, which takes 4 to 16 ms over the whole list. Keeping them ready would cost memory all the time for a question that is almost never asked.

The same trip answers questions about what is around any item. `sibling:package.json` finds what has one of those next to it, `descendant:*.psd` the folders that have one at any level, `parent:<date:today>` what is in a folder changed today, and `ancestor:<…>` the same with all the folders above. Another word can be attached to say what to look at in the relative, and that is how `parent-size:`, `child-dm:`, `ancestor-name:` and the rest of Everything's words work here, without a list of each one: `parent-size:>1gb` is the same as `parent:<size:>1gb>`.

`picture:`, `video:`, `document:` and the others are the filters of the bar written as text, so they fit in a favorite, in a group or after a `!`. The complete list, with the Portuguese names next to Everything's, is in [docs/search.md](search.md), and a test checks that it hasn't left out any word.

## Duplicate files

![The files in the demo folder that have a copy in another folder](duplicates.png)

`repeated:` leaves in the list only the files that have another one with the same name and the same size. It works within the rest of the search: `repeated: ext:jpg` compares only the photos, and `repeated: downloads\` only what is in Downloads. "Duplicate files", in the Search menu, turns the term on and off, and writes it as `dupe:name;size`, which means the same. With `repeated:name` the same name is enough, and you can choose other things: `repeated:size;ext` finds copies that changed their name. Size alone works too, but almost every small file has another of the same size. Everything's `dupe:` and its variations work and, as there, on its own it only looks at the name.

`unique:name;size` is the opposite, the files that have no equal, and `distinct:name;size` leaves one of each. Together with `repeated:`, `dupemin:3` asks for the groups with more than two equal files, `dupefrom:d:\backup` for the files that have one of their equals there, and `dupecount:1` shows only one from each group. A file is only compared with what the rest of the search finds, so both folders have to be in it: `<downloads\|d:\backup\> dupefrom:d:\backup`.

Snout compares name and size and doesn't open the files, so two duplicates are almost always copies, but that is not a guarantee. It is worth looking before deleting.

## Size and date

![The list with only the files over 50 MB in the demo folder](sizes.png)

`size:>1gb` and `date:today` are terms like any other: they can be combined with pieces of the name, with a disk or with a filter. The Search menu has the most common ones ready, and writes the term in the field instead of keeping a hidden filter. Whatever is limiting the list stays in sight, and erasing the text undoes it.

The words work in English and in Portuguese, with Windows in any language, and they are the same as Everything's wherever it already has one. The day and the month are read in the order you see them in the list. The service runs under another account and doesn't know what that order is, so the window sends it along with the search. When the day turns, a list that depends on dates is redone, even if nothing changed on disk. One that counts hours or minutes is redone every 10 seconds.

There are four dates: `date:` is when the item was modified, `created:` when it was created, `accessed:` when it was last accessed, and `changed:` when Snout saw it being created, renamed, moved or modified. A day can carry a time, as in `date:2026-12-28T14:30` or `date:9:00..10:30`, and `changed:2hours` counts back from now. `7days` means whole days, today included, and `last7days` counts to the second, as in Everything. The "Other dates and attributes" submenu, in Search, has the most common ones.

The last access date deserves some distrust. Windows turns it off on many computers and, where it is on, NTFS only records it if the previous one is more than an hour old. It also doesn't note in the change journal that a file was read, so the index keeps the date it saw the last time the file changed or the disk was read in full.

`attributes:hidden` or `attributes:h` finds items by their file attributes, with the letters Explorer shows. They are also a column.

A value on its own means the rounded one: `size:10mb` finds from 9.5 to 10.5 MB. If the term doesn't make sense, the list is left empty and says which one it was. Ignoring the error would show files you asked not to see.

The size of a folder is the sum of what is in it, so `size:>1gb` also brings the large folders. `file:` leaves only the files.

## Recent changes

Ctrl+J, or the end of the Search menu, opens a list of what was created, renamed, moved, sent to the Recycle Bin or deleted, newest first. The field searches the name and the folder, both the current and the previous ones, and `!word` takes out whatever has the word. Enter shows the item in its folder or, if it no longer exists, just the folder.

Snout doesn't store this past. NTFS already writes it down in the change journal, and the service reads the last 16 MB of each one when someone opens the list, which takes about 70 ms here and leaves nothing in memory. How much time that covers depends on how busy the disk is, and a large build fills it all in no time. Disks without a journal and network folders are left out. Linux has no such journal, and there [the service does the writing down](linux.md#what-changed-last).

The journal records far more than anyone cares about. A file that lasted less than a minute isn't listed, and neither is the swap programs do when saving, writing next to the original and then putting the new one in its place. The Windows and program folders, along with AppData, only come in if you check the box.

A deleted file no longer has permissions that say who could see it, so the folder it was in answers for it. You only see what happened in a folder that still exists and that Windows lets you open. Of a file that left an open folder for a closed one, all you learn is that it is no longer there.

## Text inside files

`content:"tax return"` searches the text inside files, and the command is in the Search menu. It has no index: each file found by the rest of the search is opened and read on the spot, so `ext:pdf;docx content:"tax return"` finishes long before the term on its own. The status bar shows how many have been read, the hits enter the list as they turn up, and changing the text stops the reading. Capitals and accents make no difference unless the search asks for it: the [ways of comparing](#how-a-term-is-compared) and regular expressions work here too, with `^` and `$` at the start and end of each line.

A term like this can be in a group or after a `!`, and `|` joins two of them. What has no answer is mixing the two sides at a point where neither can answer alone, as in `photo|content:invoice`: the service knows which files have photo in the name, the window would only read the ones it found, and the others would be left out without anyone knowing. In those cases the list is empty and says why. The combinations that work are in [docs/search.md](search.md#what-is-inside-the-files).

The service never opens a file, because it runs as SYSTEM and would show one person what belongs to another. The reading is done by a separate process with the permissions of whoever searched, and it ends when the reading does. That way the window stays at the same 4.5 MB after a search like this. The process only tells the window which positions stay, and the window passes them on to the service, which treats the result like any other list.

Plain text is recognized in UTF-8, UTF-16 and the old Windows encoding. Word, Excel, PowerPoint and LibreOffice documents are opened by Snout itself. PDF, RTF, email and the old Office formats go through the readers installed in Windows, the same ones Explorer's search uses. Since some of them come from other programs, they work in a second process, with no permission to write or to start another program and with limits on time and memory. A reader that hangs loses only that file, and the status bar says how many couldn't be read. What is only in the cloud isn't downloaded. On Linux [each format has a different reader](linux.md#what-is-inside-the-files).

## What a file says about itself

`width:>1920`, `duration:>10min`, `artist:coltrane`, `camera:canon` and `datetaken:2024` look at what is recorded inside photos, music, videos and documents, and `sha256:` finds the file with that checksum. The most common names have a word of their own in both languages, and `prop:System.Author:ana` reaches any other that Windows knows. "More columns…", at the end of the columns menu, puts any of them in the list, except those that already are one of the usual columns, such as the date created. Clicking the title of the new column sorts by it, and items without the property go to the end in both directions.

The index keeps none of this, because it would multiply the memory to serve few files. The values are read on the spot, with the Windows property system, only for the rows on screen or for what the rest of the search has already found. The readers are the same as Explorer's, some of them installed by other programs, so they are used by the same locked-down process as the content search. It ends three seconds after the list stops scrolling, and the window keeps only the text of the last 600 rows. With none of these columns on, none of this runs.

The CRC-32, MD5, SHA-1 and SHA-256 checksums need to read the whole file. That is why they are only calculated when the column is in the list or when the search asks, and in a search they come last, after everything that decides faster. Windows itself does the math, except for CRC-32, which it doesn't offer.

## Seeing without opening

![The pane next to the list, with the photo selected](preview.png)

Ctrl+Shift+P, or the View menu, opens a pane next to the list with the selected file: photos, a frame of the video, the beginning of a text or source file, and the pages of a PDF, which turn with the mouse wheel. Dragging the edge of the pane changes its width. The text can be selected and copied, and only the first 64 KB are shown.

The images come from the same place as the thumbnails. PDFs use the reader that ships with Windows, in a process that draws one page and ends, because inside the window it would leave about 75 MB behind. With the pane open the window stays between 5 and 7 MB. What Windows can't draw appears with the file's icon and details, and a Word document only has a preview if Office is installed. A file that is only in the cloud isn't downloaded for this.

## Folder pane

Ctrl+B, or the View menu, opens on the left the tree of disks and network folders. Choosing a folder writes its path in the field, with a backslash at the end, and the search then covers only what is in there. What was already typed stays, and the next folder takes the place of the previous one. "All folders", in the first row, removes the limit. The path also works the other way around: type it, paste it or open it from a favorite, and the tree opens up to that folder.

The arrows move through the folders, Enter goes to the list, and starting to type goes back to the field. A level is only read when it is opened, and is forgotten when it is closed, so opening it again shows what is on the disk at that moment. The window itself does the reading, with the permissions of whoever is using it, and a slow disk doesn't freeze it. The folders Windows hides from everyone and the ones that only point somewhere else are left out. In a window too narrow for the tree, the list and the preview, the tree is what goes, and the limit stays written in the field.

The control is the Windows one, created when the pane opens and destroyed when it closes. With the tree open down to a folder inside Windows, the window went from 4.4 to 4.6 MB.

## Exporting the list

Ctrl+S saves what the search found to a file: a CSV spreadsheet, with everything the columns show, even the hidden ones, or a text file with one path per line. With several items selected, only those are saved. The writing is done by a separate process, in chunks, so you can keep searching: the whole list here, with 755,000 items, came to 113 MB and took about 9 seconds in the development build.

The spreadsheet also takes the "More columns" that are on screen, with what the window shows in each one and the dates in the format of the usual date column. For that each file has to be opened, so the status bar counts how many are done, and File > Stop exporting gives up in the middle, leaving nothing behind and not touching the file that already existed. The separate process first saves the list to a temporary file, because the service wouldn't hold on to it for that long. Closing the window interrupts nothing. The text file with one path per line and the Everything list have no room for these columns.

## Saved lists

Ctrl+S also saves the list as an `.efu` file, Everything's list format, and Ctrl+O opens one, made here or there. It is good for knowing what is on an external drive that is in a drawer, or for comparing a folder with what it was last month.

The list opens in a window of its own, with the file name in the title and in the search field and the date it was saved in the status bar, so that it isn't mistaken for the disk. The usual searching, filters, sorting and selection work there, and nothing changes on its own: whatever is renamed or deleted keeps appearing as it was. The creation date and the attributes come along, so `created:2024` and `attributes:hidden` also answer. The folders left out of searches and the network folders don't apply to it, and whatever is about the whole computer is grayed out in that window's menus: Options, Recent changes, Disks in the search, Search from a browser and the folder pane.

The file is read, and the searches answered, by `snout-cli`, started by that window, with the same engine as the service and a pipe only that person can enter. The service opens nobody's files, and the memory of the list goes away when the window closes.

## From a browser

"Search from a browser", in Options or in File > Outside the window, makes Snout also answer at `http://127.0.0.1:8321/`, with the same search, the filters and sorting by column. It is off by default. It is good for looking for a file on the computer from your phone, or for another program to ask questions: with `&json=1` in the address the answer comes in JSON, with the names Everything's server uses (`search`, `offset`, `count`, `sort`, `ascending`, and `case`, `diacritics`, `wholeword`, `path` and `regex` for the way of comparing).

Only names, folders, sizes and dates go out. Recent changes and disks have no page. There is no way to download anything, and searches that depend on opening the files, such as `content:`, are refused, because saying which ones have a word would already be telling what is in them. The pages have no scripts in them.

By default only this computer is served, and a web page open in the same browser can't read the list. Neither can the computer's other accounts: without a password, Snout asks Windows who owns the program that made the request, and only answers those of its own account. Even so, without a password the answer never includes the network folders, which belong only to whoever added them to the search. With the password they do appear, to whoever knows it. To serve the other devices on the network you have to create a password, and the Windows firewall asks once whether to allow it. The registry keeps only the result of a slow calculation made with the password, from which it can't be recovered, and a wrong password costs a second to whoever tries. The connection isn't encrypted: on someone else's network the password could be seen going by, so this is for the network at home.

The answers come from a process in your own account, 1.8 MB in the development build, which only exists while the option is on. The service, which runs as SYSTEM, doesn't go near the network.

## History

![The latest searches, open below the arrow in the field](history.png)

The arrow at the end of the field, Alt+↓ and the Search menu show the last 20 searches. Choosing one writes its text in the field, and Ctrl+Z brings back what was there.

When you pause while typing, the saved searches that continue what is written appear below the field. The arrows choose one, Enter or Tab writes it, and Esc dismisses them until the field is emptied. With none chosen, Enter opens the first result as always, and someone who types without stopping doesn't even get to see them. They can be turned off in Options or in the history menu.

The list changes with every letter, so saving every text would fill the history with pieces of words. What goes in is the search that led to opening, copying or changing an item, and the one that stayed two seconds on screen with results. The latter is only saved when you move on to another search or close the window, because a pause in the middle of a word also lasts two seconds. A repeated search goes back to the top of the list instead of appearing twice.

Only the text is saved, without the filter of the bar or whatever is on in "Compare names". It is kept in the Windows Registry, in `HKCU\Software\Snout`, in the account of whoever searched and without encryption. The same menu lets you clear everything or stop saving, and stopping doesn't erase what was already there. Uninstalling erases the history of whoever uninstalled.

## What has been opened

Snout counts how many times it has opened each item, and when the last time was. "Times opened" and "Last opened" are in "More columns…", and clicking the title of either one brings what is used most to the top. In a search, use `runcount:>3` and `daterun:today`. Only what was opened from Snout counts, because it can't see what is opened from Explorer or from another program.

The count is kept in each person's registry, and not in the index, which belongs to the whole computer. It holds up to 5,000 items and, when full, lets go of the ones that have gone the longest without being opened. Renaming an item from Snout takes its count along. In the Search menu, under History, you can reset the counts or stop counting, and uninstalling erases everything.

## Favorites

![The favorites menu open, with the current search marked and the star filled in](favorites.png)

The star in the field, Ctrl+D or the Favorites menu save the current search, and the same gesture removes it. A filled star means it is already saved. Unlike the history, the filter of the bar goes along: "beach" in Pictures and "beach" in All are two favorites, and you can save just a filter.

![The organize screen, with a favorite that was given a name and the field to change it](organize.png)

"Organize favorites", in the same menu or with Ctrl+Shift+D, gives each one a name and changes the order. Without a name, the menu shows the search itself. Everything takes effect right away, with no confirm button, and the name is saved as you type. If you remove a favorite by accident and save it again right after, it gets back the name and the place it had.

The "Folder…" button on the same screen puts the favorite in a folder, which becomes a submenu of the Favorites menu. The folder exists as long as there is a favorite in it. Renaming it or moving it up or down applies to all of them at once, and removing it only lets the favorites go. A version of Snout from before the folders doesn't show the favorites that are in one, but doesn't erase them either.

Nothing leaves this list on its own. It holds up to 30, and when it is full Snout says so instead of forgetting the oldest. If the registry can't be read, it shows the error and doesn't write over what is there.

Favorites are kept in the same place as the history and are also erased when you uninstall.

## Options

![The options screen in the folders section, with two left out of searches and two on the network](options.png)

Ctrl+P or the File menu open the options, divided into sections so that the screen doesn't turn into a wall of boxes. There is no save button: each change takes effect right away, and the search behind the screen already shows it. Almost everything there is also in some menu; the global shortcut, the folders left out of searches and the network folders are only there.

A shortcut opens Snout from anywhere. Windows already offers this in Start menu shortcuts, at no cost in memory, but Explorer is what answers the key, and in the six times I measured it took three seconds to open the program. So if you choose a shortcut, a process of about 1.5 MB stays waiting for it, starting along with Windows, and the window appears in about 60 ms. If you don't choose one, there is no process at all. Snout refuses a shortcut that already has an owner and the ones the keyboard uses for typing: on the Brazilian layout, Ctrl+Alt+Q is the slash.

The folders left out of searches disappear from the results with everything in them, only for whoever chose them. The index belongs to all the users of the computer and stays complete, so this is for cleaning up the list and not for saving memory: each search takes about 1 ms longer. The status bar says how many folders are left out, because without that a file inside them would seem not to exist.

Network folders join the search from here, up to ten of them, by the letter of a mapped drive or by the name of the server. The service has no way of reading them, because the permission belongs to the account of whoever is using the computer. So the window reads each one and sends the list to the service: when it opens, every minute while it is in view, and right after you do something with a file. The names only appear to whoever added the folder. If the server is off, the last reading stays in effect.

The "Disks…" button, which is also a line in the File menu, shows each disk and how it is doing: in the search, being read, closed to the service or left out. From there you can take a whole disk out of the index, put it back and have all of them read again. This is different from the folders left out of searches: there is only one index, so what changes there changes for everyone, and the index really gets smaller. Taking out D: here brought the file from 24 to 15 MB. That is why only an administrator can do it. The window isn't one, so it opens `snout-service` asking for the Windows confirmation, and the service does the checking, refusing the request from any other program. A disk that was left out stays out after being unplugged and plugged in again, because what is kept is the number it got when it was formatted, and not the letter. The last one can't be taken out. While the disks are being read again the search goes on with the previous index, and each one is swapped as soon as it is ready. What is lost is the date of the last change, which starts over empty.

The folder picker is the Windows one, opened in a process just for it, the same as for "Copy to". Inside the window, it left 5 MB behind until the window closed.

## Tray icon

It is off by default, and you turn it on in Options or in View > Window, as "Icon near the clock". A click on it brings the window, and the right button also opens another window, opens the options or exits everything. The icon is shown by the same process that waits for the shortcut, so that there aren't two, and it starts with Windows. With just the icon it takes 1.8 MB, against 1.5 with just the shortcut. Exiting removes the icon until the next time Snout is opened. Windows 11 usually puts new icons behind the small arrow next to the clock, and all you have to do is drag it out.

Closing the window still ends its process, and the icon stays. If you'd rather find the window as it was, with its tabs and its search, turn on "Closing keeps the window in the icon": the X then only hides the last window, which stops following the disks but still takes up its 4.4 MB. File > Exit really closes it.

## Keyboard shortcuts

Any command in the menus can have the key you want, including the ones that come with none. The screen opens from Options or from the Help menu, finds a command by its name or by the menu it is in, and the change takes effect right away in all the windows. The menus and the help screen start showing the new key.

If the key already belongs to another command, the screen says which one and asks you to press it again, and then it changes owner. You can't choose one that is used for typing, such as a letter on its own or, on the Brazilian layout, Ctrl+Alt+Q, nor the ones the window uses for moving around and editing. "Restore" gives a command back its original key, even if another command has it.

Only what changed is saved. If you changed nothing, nothing extra is loaded, and if you did, you get what is new in the next versions without losing your choices.

## Several items at once

![Three files selected in the list, with their total in the status bar](selection.png)

Selection works as in Explorer: Ctrl and Shift with a click or with the arrows, a dragged rectangle, Ctrl+A and invert selection. The status bar then shows how many items are selected and how much they take up, and copying, cutting, taking to another folder, deleting, properties and the Windows menu apply to all of them, even in different folders.

The list changes on its own when the disk changes, and the selection can't slip to the neighbor. The window keeps only the positions, in ranges, so selecting seven hundred thousand items weighs almost the same as selecting one. The service is the one that knows which file is at each position, and it carries the selection from one list to the next. A file renamed or moved within the same disk stays selected, and a deleted one leaves the selection instead of giving its place to another.

Sending more than one item to the Recycle Bin asks first, with the names and the size, and so does opening many at once. Each action takes up to 50,000 items, and the Windows menu up to a thousand, because it examines them one by one.

## Renaming several

![The rename screen, with four photos numbered in the order of the list](rename.png)

F2 with one item changes the name right there, in the list. With several, it opens a screen with the before and after of each one, which is redone as you type.

The new name is a template: `beach <001>` numbers the items in the order of the list, `<date> <name>` puts the date modified in front, and `<name:1-8>`, `<name:-4>` and `<name:lower>` keep a piece of the name or change its case. The Insert button shows the parts there are. You can also just replace one piece of text with another, with a regular expression if needed, and then `$1` is what the first group found. The extension stays as it is, unless the template says `<ext>` or you ask for the replacement in it too.

The button only lights up when all the names are valid. A name that Windows doesn't accept, that already exists in the folder or that would end up the same as another selected item's gets a warning, and the line below says what the problem is. Swapping `a` for `b` and `b` for `a` works: one of them goes through a temporary name.

Explorer does the renaming, in a single operation, so one Ctrl+Z there undoes it all at once. If an item can't change, because it is open in another program, for example, the ones that had already changed go back to their previous names. Up to 5,000 items can be renamed at a time.

No file is ever replaced. The name can be taken after the screen has checked it, and Explorer, told not to ask anything, would put one on top of the other. So the renaming asks for a free name in case of a clash: if the name it ends up with isn't the one asked for, it stops there, puts them all back and says which one it stopped at.

## In the terminal

`snout-cli.exe` does the same search in a terminal and ends. The installer puts it with the others, in `C:\Program Files\Snout`. To call it by name alone, turn on "“snout-cli” in any terminal", in Options or in File > Outside the window, and open a new terminal:

```powershell
snout-cli ext:pdf "tax return" -sort date -n 10
snout-cli -path . -filter pictures -name -size -width
snout-cli "size:>1gb" -export-csv large.csv
snout-cli content:contract -json | ConvertFrom-Json
snout-cli -path E:\ -export-efu external-drive.efu
snout-cli -filelist external-drive.efu ext:mkv
```

The option names are the ones of Everything's `es.exe` wherever it has an equal one, and `snout-cli -help` shows them all: `-r` reads a regular expression, `-i`, `-a`, `-w` and `-p` change the way of comparing, `/a` chooses by attributes with the letters of `dir`, and `-sort` and the columns reach all four dates. The list comes out as text, CSV, TSV or JSON, with the same properties the window can show. The folders left out of searches stay out, except with `-all`. The exit code is 0 when it worked, 6 when it didn't understand the request and 8 when the service is stopped. Finding nothing is only an error with `-no-result-error`, and then it is 9.

The output follows the code page of the terminal, which is what PowerShell and `cmd` expect from a program, and `-utf8` changes that. `>`, `<` and `|` have a meaning of their own in both, so a search with any of them goes in quotes.

That option puts Snout's folder in the PATH of the account that turned it on, and the one for the whole computer doesn't change. It is off by default, and turning it off or uninstalling removes only what it put there: if you already had the folder in it, it stays.

The window takes the same search options: `snout.exe -path C:\Photos -filter pictures -sort size beach` opens with all that in place, or hands it to the window that is already open. With `-new-tab` the search goes to a new tab in it, and with `-new-window` to another window. `-sort` also takes the properties, as in `-sort width`, even without their column in the list.

## In Explorer

In Options, or in File > Outside the window, you can add a line "Search here with Snout" to the right-click menu of folders, of disks and of the empty space inside a folder. It is off by default, applies only to whoever turned it on, and goes away along with Snout. On Windows 11 it is under "Show more options", because the short menu only accepts programs installed in another way.

It is just a registry entry that Explorer reads when it builds the menu, with nothing of Snout loaded inside it.

## Thumbnails

![The photos in the demo folder as a grid, with thumbnails](grid.png)

The View menu swaps the list for a grid, with thumbnails in three sizes, and Ctrl with the mouse wheel goes from one to the next after the largest [text size](#text-size). It is the same Windows control in another mode, so the keys, the selection, the menus and renaming work the same way. Resting the mouse on an item shows its full name, folder, size and date.

Windows makes the thumbnails, in the same cache Explorer uses, and the window only asks for the ones on screen. It keeps those and a few neighbors. The others are erased as the list moves, and going back to the list lets go of them all. For a OneDrive file that hasn't been downloaded yet, only what is already in the cache appears, because scrolling the list can't download a whole folder.

The icons of programs and shortcuts come straight from the files. Asking Explorer would be shorter, but it keeps each one inside the window and never lets go: scrolling past 377 shortcuts took its memory from 5 to 30 MB. Done this way it is 7.

## Text size

Ctrl with the mouse wheel, Ctrl++ and Ctrl+- change the text of the list, from 80% to 200% of its size in Windows, and Ctrl+0 goes back to normal. The rows and the size, type and date columns follow, and what was on screen stays on it. After the largest size, the wheel moves on to the thumbnails, and turning it back brings the list as it was. The size is remembered and applies to all the windows.

## What is shown and what a click does

Some things are a matter of taste, and they are in View and in Options. The menu bar, the filter bar and the status bar can get out of the way. Without the menu bar, Alt shows the menus while you use them, and without the status bar the notices about shortcuts created and lists exported still appear for a few seconds. F11 uses the full screen and, pressed again, puts the window back where it was.

In the list you can alternate the background of the rows, open with a single click, have a double click on the folder column open the folder instead of the file, and choose whether the size column shows bytes, KB, MB or whichever unit is shortest. If you like to start with a clean screen, you can leave the list empty until you type something, and clear the search when the window is minimized or put away in the icon. A Ctrl+Z still brings it back.

None of this changes unless you choose it, and nothing extra is loaded.

## Tabs and windows

![Three tabs, each with its own search and filter](tabs.png)

Ctrl+T opens a tab, and each one has its own search, its own filter, its own [way of comparing](#how-a-term-is-compared), its own sort order, its scroll position and whatever was selected. Ctrl+Tab goes to the next one, the middle mouse button or Ctrl+W closes it, and Ctrl+Shift+T brings back the last one closed, up to ten. With a single tab the strip doesn't appear, and nobody loses a row of the list to it.

Only the tab in front has a list. The others keep the text and little else, and the search is redone when you come back, in milliseconds: twenty tabs added 0.5 MB. The selection comes back if the items are still the same and there are no more than a thousand, or if it is the whole list.

Ctrl+N opens another window, with an empty search and the look of the one in front, and each has its own search, filter and sort order. The title carries the search, so that you can tell which is which on the taskbar. They all live in the same process: measured here, the second one added 0.2 MB, and in a process of its own it would add another 4.4. What you change in Options, in the favorites or in the theme applies to all of them right away. To open a new window from outside, from a shortcut for example, use `snout.exe --new`.

## The look

The colors are graphite and amber. Full amber only marks where you are and what you chose, and the piece of text that was searched for is highlighted in the name and in the folder in a weaker tone, because it repeats on every row. The measures, the corners, the colors and the reason for each rule are in [docs/design.md](design.md). They apply to all the screens and to the installer. In the menus only the painting is ours: the text, the keyboard and the submenus stay with Windows, and "More Windows options" is left entirely to it, because the contents belong to other programs. The theme follows Windows or stays always light or dark, depending on what you choose in Options or in View > Theme, and in high contrast the colors are the ones the user chose there. In that mode Windows itself draws the menus, and they have no icons. The main window, the grid, the help screen, the options, the screen for organizing favorites, the notices, the installer and the Edit menu were checked with it on, in the Aquatic theme, including turning it on and off with Snout open. The text is in Portuguese when Windows is in Portuguese and in English otherwise.

![The same search with Windows in the light theme](light.png)

The list is still the Windows control, which takes care of the keyboard, the scrolling and the screen readers. Only the drawing of the rows is ours, because the original has no dark theme and can't highlight a piece of the text.

The logo is a cat's snout in four shapes and three colors, with no gradient or texture. The previous version had fur, stripes and a shadow, and said too much for an icon. It is drawn by VectorCraft, driven by a script, `assets/logo.ps1`: changing a color is changing one line and running it again. The original is `assets/snout.svg`. From 16 to 32 pixels the drawing is redone to land on whole pixels, and at 16 and 20 it loses its whiskers, which would get tangled up with the nose at that size.
