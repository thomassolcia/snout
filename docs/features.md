# Features

## Search

- Results change at each letter, by name, folder, type, size, date or attributes. See the [search guide](search.md).
- `content:` looks inside documents, PDFs and code.
- Photos, music and videos can be found by what is recorded in them, such as size in pixels, artist or camera.
- `repeated:` finds duplicates and `empty:` finds empty folders.
- Ctrl+J lists what was created, renamed, moved or deleted.
- External drives join the search when plugged in. On Windows, network folders can be added in Options.

## Results

- A list with the columns you choose, or thumbnails.
- A preview pane for photos, videos, text and PDF (Ctrl+Shift+P).
- A folder pane to search in one place (Ctrl+B).
- Tabs and more than one window.
- Light, dark and high contrast themes.

![The preview pane next to the list](preview.png)

## Files

- Open, copy, move, rename and delete, one or many at once.
- Rename many with a template such as `beach <001>`, seeing the result before.
- Export the list to CSV, to text or to `.efu`, the format Everything uses.

![Renaming four photos at once](rename.png)

## Shortcuts to searches

- Ctrl+D saves a search as a favorite.
- Alt+↓ shows the last 20 searches. You can clear them or turn this off.

## Outside the window

Everything here is off until you turn it on in Options.

- A shortcut that opens Snout from anywhere.
- An icon near the clock.
- "Search here" in the right-click menu of Explorer.
- A search page at `http://127.0.0.1:8321`. Other devices can use it only with a password.

## Updates

When a new version is out, a notice appears at the end of the menu bar. On Windows it downloads and opens the installer, and on Linux it opens the download page. To check at any time, use Help › Check for updates.

## Command line

```powershell
snout-cli ext:pdf "tax return" -sort date -n 10
snout-cli "size:>1gb" -export-csv large.csv
snout-cli content:contract -json
```

The options have the same names as in Everything's `es.exe`. To call it by name on Windows, turn on "“snout-cli” in any terminal" in Options. See them all with `snout-cli -help`.
