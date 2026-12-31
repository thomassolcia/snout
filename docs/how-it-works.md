# How it works

There are two main programs. `snout-service.exe` runs as a service, keeps the index of the disks up to date and answers searches. `snout.exe` is the window: it asks the service for everything and doesn't need an administrator. It opens with the list already there in about 50 ms, so it doesn't need to sit hidden, waiting. If you want, you can choose a [shortcut](features.md#options) to open it from anywhere, or a [tray icon](features.md#tray-icon). The first time takes longer, and right after installing it reached 580 ms. Closing the last window ends the process.

## The index

NTFS keeps one record per file in a single table, the MFT. Reading that table straight from the volume is much faster than opening folder after folder, and it is what makes it possible to index a whole disk in about a second. After the first reading, the engine follows the USN Journal, the change journal in which Windows writes down every change, and only reads everything again if the journal has discarded something.

The index was designed around memory:

- Each name is stored only once, in alphabetical order and without repeating the beginning it shares with the previous one. On this computer there are fewer different names than half the number of items, so this also makes the search shorter.
- The items are in the order of the names. The position of an item already is its alphabetical order, with no separate list.
- Folder, size and dates use only the bits they need. The few values that are too large go to a separate list instead of widening the whole column. Attributes repeat so much that each combination is stored once, and the item carries only its number.
- The index file is mapped, not loaded. If another program needs memory, Windows drops those pages and reads them again when they are missed.

The full path isn't stored anywhere. In a search such as `src\*.rs` the names are read only once: that reading notes down what the name of each folder answers, and in the end each item only has to look at the folder it is in.

When a letter is added to what is already typed, the service looks only at what the previous search found, as long as that was little and the disk hasn't changed in between. Otherwise it reads all the names again, which takes a few milliseconds.

The index file is never modified. What changes afterwards goes into a small list in memory, and from time to time everything is written to a new index.

USB sticks and external drives in FAT32 or exFAT have neither the table nor the journal, and a ReFS disk doesn't have the table. With those, all that is left is opening folder after folder. The service rereads a disk like that while there is a window open, every 15 seconds at most, or right away if the free space changed or if Snout itself did something with a file, and corrects in the index only what is different. A slow reading rests longer, so as not to keep the disk busy. With the window closed or minimized, nobody rereads anything.

A disk that arrives is read separately and added to the finished index, and one that leaves is taken out of it, without rereading the others. Here an exFAT disk with 20,000 files showed up in the search 1.3 seconds after being plugged in, and was gone in less than one after being removed. A USB stick that was ejected but is still plugged in is a case of its own: it keeps its letter, and Windows goes on answering for it from memory. That is why the service also asks the device, every 2 seconds while the window is open, whether there is still media in it. If several items are selected at that moment, the swap waits up to two minutes, so that someone who chose the files and only then plugged in the USB stick doesn't lose the selection.

A line of the journal is never applied for what it says: the engine asks NTFS how the file is at that moment. It is simpler than simulating each rename, and rereading a line does no harm.

## The service and the window

The two talk through a named pipe. The service holds the result of the search, and the window asks only for the piece of the list that is on screen. That is why it uses the same with ten or with seven hundred thousand hits.

Once a second the window asks what changed. So that a new file doesn't have to wait for that, the service also waits for the next line of the journal of each disk inside the computer. If the name that changed may be in the list of some window, it is told through a second connection and asks right away. A program that never stops writing to a file in the list would make the search start over all the time, so after a few warnings in a row the window gets at most four a second. External disks are left out of this on Windows. [On Linux](linux.md) it is the system's own notice that tells, and that covers them too.

Reading a volume directly requires privilege, and the service runs as SYSTEM. That weighed on some decisions:

- The executable is in Program Files and the index in a folder beside it, closed to ordinary users.
- The service gives up the privileges it doesn't use.
- Any user of the computer can ask, but only the system and administrators can open the other end of the pipe. That way an ordinary program can't pass itself off as the service. The pipe doesn't accept connections from another machine.
- The [network folders](features.md#options) are read by the window, with the permissions of whoever opened it, and the service only shows each one to that person. It is Windows that says who is on the other end of the pipe, not the window.
- An external disk is opened only at the moment of the query. With it open all the time, Windows wouldn't let it be removed safely. The ones inside the computer stay open only while there is a window.

The window uses the controls of Windows itself, with no embedded browser and no interface library.

### What each account sees

The service reads the whole disk, so it is up to it not to tell one person what belongs to another. Whoever belongs to the administrators group sees the names of everything, even with the window opened without that right, because they are only a click away from opening any folder of the computer. The other accounts see what they would find by opening the folders one by one. In one of them, `C:\Users\maria` stays in the list, because whoever opens `C:\Users` already sees that name, but nothing in it appears: not by name, not with `child:`, not among the `repeated:`. The warning about a new file goes through the same check, otherwise searching for a name would be enough to know when someone else touches a file called that.

Windows is the one that decides, with the groups of the account and everything else its rules take into account. NTFS stores each set of permissions only once and gives it a number, and the index notes the number of each folder, which takes about 0.2 MB. Here, 177,000 folders use fewer than a thousand sets. So the service asks once per set, which takes about 30 ms when the window opens, and a permission that changes comes through the journal like any other change. On a ReFS disk, or on an NTFS one with no journal, there is no such number, and the folders that aren't open to everyone are asked about one by one. FAT32 and exFAT have no permissions, and what is on them appears to everyone.

Since the answer of one folder counts for the others with the same number, the service checks that it opened the right folder, and not a link put in its place, and that the number is still that one. Without an answer, the folder counts as closed.

## Installing and removing

You need stable Rust with the Microsoft build tools. To make the installer:

```powershell
powershell -ExecutionPolicy Bypass -File package.ps1
```

The `snout-setup.exe` that comes out of it is a single file. It copies the programs to `C:\Program Files\Snout`, registers and starts the service, creates the Start menu shortcut and adds itself to the Windows list of apps, which is also where you remove it from. Running a newer version again updates it and reuses the index.

![The installer, here updating a Snout that was already on the computer](installer.png)

The installer's window runs as the person who opened it, and only the copying asks for an administrator. That way the Snout that opens at the end doesn't inherit the privilege. To install without a window, use `snout-setup.exe --apply` in an administrator terminal.

Removing erases the program, the service, the index, the history, the favorites and the options, and undoes whatever was turned on in File > Outside the window. Windows doesn't let a program be deleted while it is running, so the uninstaller itself goes to the system's temporary folder and disappears when the computer restarts. The service's log is in `data\service.log`, in the installation folder.
