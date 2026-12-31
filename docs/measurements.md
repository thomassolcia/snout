# Performance

Measured in December 2026 on a Ryzen 7 9800X3D with 32 GB, on Windows 11, against Everything 1.5.0.1427b. Memory is private memory, adding up the service and the window.

## Memory

| | Snout | Everything |
|---|---|---|
| Window open | 6.3 to 8.1 MB | 90.4 to 168.6 MB |
| Thumbnails full of pictures | 10.7 MB | not measured |
| Window closed | 1.7 to 3.3 MB | not measured |

Snout had 750,000 to 817,000 items. Everything had 725,000 in the first figure and 933,000 in the second, a day later. While reading the disks from scratch, Snout uses up to 152 MB for about a second.

## Speed

| | Snout | Everything |
|---|---|---|
| Search by name | 2.5 to 2.8 ms | 1.7 to 3.1 ms |
| Regular expression | 7.1 to 8.0 ms | 13 to 42 ms |
| Search by path | 4.4 to 7.4 ms | 2.7 to 20.8 ms |
| Search by size or date | 3 to 5.6 ms | 0.4 to 2.6 ms |
| From the key to the list on screen | 4 to 15 ms | 2 to 3 ms |
| New file on screen | 6 ms | 5 ms |

Name and regular expression were measured with 817,000 items in Snout and 933,000 in Everything. Path, typing and new files, with 1.2 million in both.

## Linux

On Ubuntu 26.04 inside WSL 2, with 1 million items:

| | Snout |
|---|---|
| Service, idle | 1.5 to 1.7 MB |
| Window | 1.0 MB of its own, 7.5 MB with the parts the system shares |
| Search, inside the service | 3 to 6 ms |
| New file in the list | 2 ms |
