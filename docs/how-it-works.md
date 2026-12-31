# How it works

Snout is three programs:

- `snout-service` keeps the index and answers searches. It runs in the background.
- `snout` is the window. It asks the service for the rows on screen, and nothing else.
- `snout-cli` does the same search in a terminal.

Closing the window ends its process.

## The index

On Windows, the service reads the NTFS file table straight from the disk, which takes about a second, and then follows the change journal Windows keeps. On Linux, it opens the folders one by one and listens to `fanotify`. Disks with no such notices are read again from time to time.

Three choices keep it small:

- Each name is stored once, in alphabetical order.
- Paths are not stored. They are put together when needed.
- The index is a mapped file, so the system can take it out of memory.

Changes go to a short list in memory, which is written to a new index from time to time.

## Privacy

- Your files and searches never leave your computer.
- Once a day Snout asks GitHub for the number of the latest version. You can turn this off in Options.
- Administrators see the names of every file. Other accounts only find what they could reach by opening folders. On Linux, only root sees everything.
- The service never opens your files. Searches inside them run with your own permissions.
- On Windows, the service runs as SYSTEM, gives up the privileges it doesn't need and accepts no connection from other computers.

## The interface

The window uses the native controls on Windows and does its own drawing on Linux. There is no browser and no interface library in it: a test version for Linux, made with GTK 4, used 20 MB, against 0.9 MB for this one.
