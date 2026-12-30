# The rules of the design

Snout draws its own window, so nothing stops each screen from coming out with a different margin, corner and tone. That is what started to happen when the screens went from one to five. This document says what things should look like and why. The numbers live in [`src/design.rs`](../src/design.rs) and the colors in [`src/theme.rs`](../src/theme.rs), and a test refuses any measure or color written directly in a file that draws.

The theme is the one in Windows or the one the user picks in Options, and it applies to the whole of Snout, including the menus and scroll bars that Windows draws. High contrast comes before that choice.

The rules apply to the main window, the menus, the help screen, Options, Organize favorites, Keyboard shortcuts, Recent changes, Disks in the search, the notices and the installer. The drawing of each part is also a single one, the `Brush` in [`src/paint.rs`](../src/paint.rs), so that one screen doesn't end up with a button slightly different from another's. On Linux the drawing is done by another `Brush`, the one in [`src/bin/snout/linux/brush.rs`](../src/bin/snout/linux/brush.rs), with the same measures and colors and the same test. A new file that draws goes into the test's list (`FOLLOWERS`). The exception is the "More Windows options" submenu, explained further down.

## Only one color calls attention

Amber marks where the user is and what they chose: the line under the field being typed in, the bar of the chosen row, the star of a saved search, the mark of what is in effect in a menu, the main button of a screen. If it appears anywhere else, it stops saying that. The sort arrow, the magnifying glass and the filters use the text colors.

Each screen has a single main button, in amber: the one the user is expected to press to leave. In Options, in Organize favorites, in Recent changes and in Disks in the search it is "Close", because there each change already takes effect right away, and in the help screen too. In a notice with a single button, it is that one. The other buttons have only the outline.

The highlight of the text that was found is the most delicate case, because it repeats on every row. That is why it is a weak background with brighter letters, and not full amber.

| Name | Dark | Light | What for |
|---|---|---|---|
| `back` | `#1B1A18` | `#FBF9F5` | background of the window |
| `field` | `#282622` | `#FFFFFF` | background of whatever takes text |
| `text`, `muted` | `#ECE9E3`, `#A59F94` | `#26231E`, `#6B6458` | what is read first, and the rest |
| `line` | `#38352F` | `#E2DCCF` | outlines and divisions |
| `accent` | `#F2B33D` | `#B57808` | focus and choice |
| `stripe` | `#22201D` | `#F7F4EC` | every other row of the list, for those who turn on alternating rows |
| `hover` | `#282622` | `#F5F0E6` | under the mouse, halfway between the background and the chosen |
| `chosen` | `#35322C` | `#EEE5D3` | chosen, a lit button, or the line pointed at in a menu |
| `mark`, `on_mark` | `#4D3D1E`, `#FFD98C` | `#FFE7B8`, `#5E3D00` | text that was found |
| `select`, `on_select` | `#5A4722`, `#FFFFFF` | `#FFE1A6`, `#26231E` | text selected in a field or in the pane |

All text has a contrast of at least 4.5 with the background it appears on, and that is also checked by a test. In Windows high contrast the colors are the ones the user chose, and our part is only not to put together two that weren't made for each other. A test checks this with the four contrast themes that come with Windows 11.

Since there is no tone there between the background and the chosen one, the outline is what shows the mouse and the keyboard. The row under the mouse gets one in the color of the text, and the field and the checkbox, one in the highlight color. The keyboard's is in the highlight color and, over something already painted with it, moves inside, in the color of the letters. A button under the mouse uses the two colors of the chosen one swapped around, because painted like the chosen one it would pass for the main button, which is next to it. The track of the progress bar becomes a thin line, so that the part that moves can be seen. Whatever is disabled uses the color Windows reserves for that.

What is selected with the mouse is drawn by Windows, in its own blue: the text of a field and the rectangle dragged in the list. Painting over it doesn't work, because the blue reaches the screen first and flickers at each step of the mouse. The color is swapped where the Windows libraries ask for it, only inside Snout, in `window/highlight.rs`. The text uses `select`, and the rectangle uses `accent`, in the outline and, transparent, in the fill. A new Windows control starts out with these colors, with nothing more to do.

## Spaces and heights

The spaces go in steps of four, in pixels of a screen at 100%.

| Name | Value | Where |
|---|---|---|
| `TIGHT` | 4 | between neighbors in the same group |
| `SMALL` | 8 | inside a component, and between one and another |
| `MARGIN` | 12 | from the edge of the window to the contents |
| `LARGE` | 16 | between blocks |
| `EDGE` | 24 | from the edge of a screen or notice to the contents |
| `ROW` | 28 | row of any list or menu, filter, checkbox and status bar |
| `FIELD` | 38 | search field |
| `BUTTON`, `BUTTON_WIDTH` | 34, 112 | button with text, and the height of the field next to it |
| `PANE`, `PANE_LEAST` | 320, 200 | width of the pane next to the list, for those who never changed it, and the smallest |
| `TREE_WIDE`, `TREE_LEAST` | 240, 160 | the same for the folder pane, on the other side |
| `INDENT` | 18 | from one level of folders to the next |
| `LIST_LEAST` | 320 | what the two panes have to leave for the list |
| `PARTS_WIDE` | 168 | the list of sections in Options |
| `TAB_WIDE` | 200 | a tab, while there is room for all of them |
| `HINTS_WIDE` | 440 | the list of suggested searches |
| `SHORTCUTS_WIDE`, `COMMAND_WIDE` | 720, 260 | the shortcuts screen, and in it the column of names |
| `PANE_ICON` | 96 | the icon in the pane, when there is nothing to show |
| `HEAD`, `TITLE`, `LINE` | 36, 28, 24 | title of a notice, title of a part of the screen, line of text |

The rows of the list are 28 because the window is for seeing many results at once. Making them taller would look nicer in a picture and be worse to use. Anyone who needs larger letters enlarges the ones in the list, with Ctrl and the mouse wheel, and then the row grows in the same proportion and is never smaller than the icon. The field, the filters, the menus and the status bar don't change with it.

Alternating rows have the same corner and the same slack as the chosen row, so that the mouse and the choice only change the color of what is already there. The tone is between the background and `hover`, and so it is quite weak. In high contrast there is no tone to spare, and the rows are all the same.

The filter bar, the menu bar and the status bar can be hidden, and the list takes their place. What disappears has another way in: Alt shows the menus while they are in use, and the status bar comes back on its own while there is a notice in it. In full screen there is no menu bar, because without the window frame Windows draws it light in any theme. There, Alt opens the same menus below the field, in a single one.

On a screen, each part starts where the one above ends: the positions are sums of these measures, and the height of the window is what the sum comes to. Changing one measure moves the rest along.

The `field` background is only for what takes text. Lists and buttons sit on the background of the window, with an outline around them, and so the mouse over them appears in the same tone everywhere.

Options is divided into sections, with their list on the left (`PARTS_WIDE`), because everything on a single sheet wouldn't fit on a small monitor. A new option goes into the section on its subject, in a block with a title: checkboxes, one per line, for what is turned on and off, and radio buttons side by side for a choice among up to four things. Every checkbox and radio button is also in a menu, and a test checks that.

What doesn't fit in a block gets a screen of its own, which Options opens with a button next to a line that says what is in it. That is the case of the keyboard shortcuts: the list on top, with a field to search it, and below, what can be changed in the chosen command. In the list, the key the user chose is in the color of the text, and the original one is muted, so that what changed can be seen at a glance.

The field that takes a shortcut looks like a text one, but is a button inside (`press.rs`). Enter, Tab and Esc on their own keep moving through the screen, otherwise someone who only uses the keyboard couldn't leave it. A choice that takes the key from another command doesn't open a notice: the line below says whose it is, and pressing it again confirms.

The tallest screens are Options and the help screen, and they have to fit on a monitor of 1080 lines at 150%, minus the taskbar and the title. The Options one refuses to compile if it goes over that, and in the help screen, which changes height with the examples, a test does the checking. A screen opens in the middle of the Snout window, but never goes past the edge of the monitor.

The pane next to the list sits on the background of the window, separated only by a line. The file is what matters there: the name comes below, in the color of the text, and the rest of the details, muted.

The folder pane is the same thing on the left side. Its rows have the height and the colors of the ones in the list, but with the menu symbols in place of the colored icons, so that the eye goes to the files first. The marked folder is always the one written in the field. If it doesn't exist, or if what is written isn't a folder, no row is marked.

The tabs are above the search field, because everything below changes with them, and they only appear when there is more than one. The one in front uses `chosen`, like the selected filter, and the close button only exists on it and on the one under the mouse. When there isn't enough room they shrink equally, with no scroll arrows. The text is aligned to the left, and not centered as in the filters, so that the beginning of the search never disappears.

## Corners and lines

Whatever is clicked or chosen has a corner of 6. A button inside another component has 4, so that the two curves don't clash. The highlight follows the size of the letters. The outline is 1, the line under the field being typed in is 2, and the bar of what is chosen is 3.

GDI only makes rounded corners with jagged edges, and bringing in another drawing library would cost memory. The four corners are calculated pixel by pixel in `paint::Round`.

## Examples

What the user can type in the search appears inside an outline, in the color of the text, and what it finds comes next to it, muted and always in the same column. Without the outline there is no way to tell where the example ends and the explanation begins. They are grouped by what the user wants to do, not by the kind of command, and an explanation doesn't hide another command in the middle of the sentence: if it matters, it gets a line of its own.

Clicking an example runs the search. Each one has to find exactly what the explanation says, and a test checks that on a pretend disk, in both languages.

## Letters and symbols

The font is the one the user chose in Windows, and in the search field it appears a quarter larger. On the screens and in the notices it is a sixth larger, because what is read there is a sentence and not a list. The symbols come from the system's own font: Segoe Fluent Icons on Windows 11 and Segoe MDL2 Assets on 10, which has the same numbers. A new symbol goes into `design.rs` with a name.

## Menus

Each line is still a Windows menu line, with the text in it. Windows takes care of the keyboard, the underlined letters, the submenus and what a screen reader receives, and we only paint. The window of the menu is also its own, so the frame and the arrows of a menu that doesn't fit on the monitor are drawn when Windows says so, in [`popup.rs`](../src/bin/snout/window/popup.rs). On Windows 11 its corners are the system's.

From left to right come the mark of what is in effect, the icon, the text and the shortcut. Each menu has only the columns it uses, and in them a line with nothing keeps its place, so that the texts stay aligned. The dot is for a choice among several, and the check mark, for what is turned on and off.

The icon is there to find the command without reading. In a menu, either all the lines have one or none does: until December 28, 2026 the ones without an obvious symbol had none, and in the middle of the others that looked like a flaw. The menus with none are the ones made only of choices, such as the columns, the sort order and the history, because there what one looks for is the mark of what is in effect. Two commands in the same menu never have the same icon, and the tests check both rules and whether all the symbols exist in both Windows fonts. In high contrast no menu has icons, because there Windows does the drawing, with the user's colors.

The line pointed at uses `chosen`, and not `hover`, because in a menu the mouse and the keyboard move the same mark, and someone using the keyboard needs to see it from a distance. A disabled line doesn't change color, and only gets the amber outline when it is the keyboard that is on it.

A Windows text field comes with its own gray menu. A new field receives ours with `give_menu`, in `window/typing.rs`, and one that only shows text has just copy and select all, because the rest would always be disabled.

"More Windows options" keeps the Windows drawing. What is in it is put there by Explorer and by other programs, sometimes with their own drawing, and painting over it would mix the two.

The suggested searches below the field have the look of a menu, with the clock in the column of the magnifying glass and the text in the column of what is being typed. The line pointed at also uses `chosen`. They don't take up the whole width of the field, because they are in front of the results, and those are what the user is watching.

In a list with folders, like the one in Organize favorites, the folder is an ordinary row with the symbol in front, and what is in it starts where its name starts. Someone who can't see the indent hears the name of the folder at the end of the row.

The menu of the tray icon is the same as the ones in the window, made with the same sheet (`Sheet`, in `popup.rs`), and the line that does what a click on the icon would do is in bold.

## States

Everything that can be clicked responds to the mouse before the click, with a background (`hover` or, inside the field, `chosen`). The main button gets a little darker, and more so when pressed. What is disabled doesn't respond, and its outline almost disappears. A button that opened a menu stays lit until the menu closes. The amber focus outline only appears when the color of the row isn't enough to say where the keyboard is. On a button it is 2, because the ordinary outline is already 1, and on the main button it goes inside and dark, because amber on amber can't be seen.

The area that accepts the click can be larger than the drawing: the star and the arrow in the field are 30 on each side, but work over its whole height.
