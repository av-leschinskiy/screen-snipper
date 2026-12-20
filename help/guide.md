# Screen Snipper

Take a screenshot of part of the screen, mark it up with a pencil or a frame, and
paste it wherever you need it. Several screenshots can be combined into one picture
on the collage board.

## Take a screenshot

Run Screen Snipper — usually with the keyboard shortcut set up for it in GNOME
Settings. The system screenshot dialog opens: select an area or a window and
confirm. The screenshot opens in the editor and is already copied to the
clipboard, so you can paste it right away if you don't need to draw anything.

Screenshots are saved to <!-- screenshots-dir -->. The drawing and the crop are
saved into that file, while the system screenshot folder keeps the screenshot as
it was taken — open it from there to start over if an edit went wrong.

## Mark up

![The editor with a frame and a pencil line drawn over a screenshot](images/editor.png)

Pick the pencil or the rectangle at the bottom left, then a color and a line
width next to them; a check mark shows the ones in use. Draw on the screenshot with the left mouse button; a click
with the pencil leaves a dot, and holding Shift draws a straight line. When you
release the button, the line is smoothed out. Drawing starts only on the screenshot itself — the
grey area around it is ignored.

To add text, pick the **T** tool, click where the text should start and type;
Enter, Escape or a click elsewhere finishes it. The text takes the chosen color,
and the width sets its size.

To cut off what you don't need, pick the crop tool (the last one) and drag over
the part to keep. The rest is cut off when you release the button, and the tool
switches back to the one you drew with. Your drawing is kept; you can crop again
to cut off more.

The mark you just added stays selected in a dashed frame: drag a rectangle by its
line or text anywhere on it to move it, press Delete to remove it, double-click
text to change it. A pencil line stays where you drew it: pressing on it starts the
next line. Starting the next mark leaves the selected one in place.

Mistakes are undone with the arrows at the top left or with the Back and Forward
buttons on the side of the mouse; a crop is undone the same way. The color and
width you choose are remembered for the next screenshot.

## Look closer

A large screenshot is shrunk to fit the window. The button at the top right shows
the current scale; click it to see the screenshot at actual size and scroll
around it, click again to fit it back.

To zoom in or out, hold <kbd>Ctrl</kbd> and turn the mouse wheel: the spot under
the pointer stays in place. To look at a detail, hold <kbd>Ctrl</kbd> and drag a
frame around it: the framed area fills the window. The wheel alone scrolls
around. The zoom shortcuts below zoom around the middle of the window; the scale button or its shortcut fits the
screenshot back. Zoomed in, the screenshot shows its pixels sharply, so even a
1px mark can be placed exactly.

## Copy and save

**Copy**, the button with two sheets next to **Copy and Close**, puts the
screenshot with your drawing on the clipboard and keeps the window open. A check
mark on the button confirms it. **Copy and Close** copies it the same way and
closes the window.
The copy stays on the clipboard after the window closes, until you copy
something else. The drawing is saved into the screenshot file when you close
the window, or at any time with the save shortcut. A dot after the title means
there are unsaved changes.

If the file can't be saved, the window comes back and offers to close without
saving. To keep the drawing, copy it before closing.

The menu at the top right saves the drawing, shows the file in the file manager
or copies its path.

The Telegram button at the bottom right saves the drawing and opens Telegram
Desktop with the screenshot attached: pick a chat there and send it. The button
is shown only when Telegram Desktop is installed.

## Combine screenshots

![The collage board with two pieces, one of them selected](images/board.png)

**Add to Board**, the button with four tiles at the bottom right, puts the
screenshot with your drawing on the collage board and closes the editor. Images
copied from other apps can be pasted on the board too, with the paste button at
the top left or its shortcut.

Drag the pieces with the mouse: near another piece they snap to its edges and
center. To remove a piece, click it and press the bin button at the top left or
Delete. **Combine** merges everything into one screenshot with white margins and
opens it in the editor, where you can draw on it and copy it.

Closing a board that still has pieces asks before discarding them.

## Window border

![The Window Border Color submenu: a grid of colors and Custom Color…](images/menu.png)

The colored frame around the editor window tells it apart from the window you
took the screenshot of. Pick its color under **Window Border Color** in the menu
at the top right.

## Keyboard shortcuts

<!-- shortcuts -->

While drawing with the pencil, hold <kbd>Shift</kbd> to draw a straight line from
the point where you pressed the button.

## Command line

- `screen-snipper` — take a screenshot.
- `screen-snipper edit <file.png>` — open a PNG in the editor.
- `screen-snipper board` — open the collage board.
