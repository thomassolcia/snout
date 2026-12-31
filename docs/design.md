# Design rules

These rules keep the screens alike. The numbers are in [`src/design.rs`](../src/design.rs) and the colors in [`src/theme.rs`](../src/theme.rs). A test refuses a size or a color written anywhere else.

## Color

Amber shows where the user is and what was chosen: the active field, the selected row, the star of a favorite, the main button. Found text gets a weaker tone of it, and nothing else uses it.

| Name | Dark | Light | Used for |
|---|---|---|---|
| `back` | `#1B1A18` | `#FBF9F5` | window |
| `field` | `#282622` | `#FFFFFF` | text fields |
| `text` | `#ECE9E3` | `#26231E` | main text |
| `muted` | `#A59F94` | `#6B6458` | secondary text |
| `line` | `#38352F` | `#E2DCCF` | borders |
| `accent` | `#F2B33D` | `#B57808` | focus and choice |
| `hover` | `#282622` | `#F5F0E6` | under the mouse |
| `chosen` | `#35322C` | `#EEE5D3` | selected |

- Text has a contrast of at least 4.5 with its background.
- In high contrast, the colors are the ones chosen in the system.

## Space

- Gaps go in steps of four: 4, 8, 12, 16 and 24.
- Rows are 28 high, buttons 34 and the search field 38.
- Corners are 6, or 4 for a button inside another part.
- Every screen fits a 1080p monitor at 150%.

## Screens

- One main button per screen, in amber.
- Changes take effect right away. There is no save button.
- Everything works with the keyboard and with a screen reader.

## Menus

- In a menu, every line has an icon or none does.
- No two lines have the same icon.
- A check mark means on or off. A dot means one choice among several.
