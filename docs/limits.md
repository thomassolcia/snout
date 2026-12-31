# Known limits

**Disks**

- On Windows, FAT32, exFAT and network folders don't report changes. A new file can take 15 seconds to appear, or a minute on the network.
- CDs and ISO images are not indexed.
- A file that a program keeps open, such as a log, only gets its new size when it is closed.

**Search**

- `content:` doesn't read text in pictures or scanned PDFs.
- `content:` and the properties can't be joined to part of a name with `|`.
- Regular expressions have no backreferences and no lookaround.
- Duplicates are compared by name and size, not by content.

**Window**

- Up to 30 favorites, 30 folders left out of the search and 5,000 items renamed at a time.
- The web page has no HTTPS and no separate users.

**Privacy**

- The total size of a closed folder is visible to accounts that can't open it.

**Windows**

- Tested only on Windows 11, with 64-bit Intel and AMD processors. There is no ARM version.
- The installer isn't signed, so Windows shows a warning when it comes from the internet.

The Linux ones are on [its page](linux.md#limits).
