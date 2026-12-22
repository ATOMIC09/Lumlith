# App design

The look of the window, picked by the user from the M6 T1 mockups (decision 121). M6 T8 to T12 build the layout, T13 the finish. Sizes are in points for a 1600 x 1000 window.

## Rule

**Every part of a screen has a reason to be there.** Before adding one, write down what the user does or decides with it. No answer, no part. That excludes:

- a number or bar the user does not act on;
- the same action or fact twice on one screen;
- a heading or label over something that is already clear;
- text that describes the page, and controls for things that do not work yet;
- scrollbars inside a panel (the world list may scroll as a page).

## Colours

| Use | Colour |
| --- | --- |
| Window background, field background, empty part of a track | `#1A1C1F` |
| Top bar, status bar | `#232629` |
| Side column | `#2A2D32` |
| Button, row under the pointer | `#3A3E45` |
| Chosen segment | `#4A505A` |
| Line between areas | `#454A52` |
| Line between worlds in the list | `#33373D` |
| Border of a button or field | `#545A64` |
| Dashed border of the drop area | `#5A616B` |
| Text | `#ECEEF0` |
| Quiet text and icons | `#AAB1BA` |
| Accent: main button, render box, progress, handles, chosen tab | `#F5C542` |
| Text on the accent, dark edge around accent parts | `#1F1A08` |
| Map outside the render box | black at 40% |

Time of day strip: `#F2A65A` at sunrise and sunset, `#8EC5F2` by day, `#1B2440` by night.

## Type

The system's interface font (decision 120), regular and semibold.

| Size | Use |
| --- | --- |
| 24 semibold | Title of the world picker |
| 17 | World name in the list, time of day |
| 15 semibold | World name in the top bar |
| 14 | Everything else; semibold for the chosen tab or segment, the main button and values in the status bar |
| 13 | End marks of the height scale |

## Measures

- Corners 3 (pictures and segments 2). No shadows.
- Top bar 48 high, status bar 36, side column 320 wide with 20 padding.
- Buttons 36 high (32 in the top bar and in queue rows), fields 34, segments 30 inside 3 padding.
- Gaps: 8 to 12 inside a group, 20 to 36 between groups.
- Render box: line 2, dark edge 1, eight square handles of 12.
- Icons are drawn by us: 16 x 16, line 1.6, round ends.

## Screens, and the reason for each part

**World picker.** One centred column, 800 wide. A click on a row opens the world.

| Part | Reason |
| --- | --- |
| World's own picture (106 x 60) | Tells worlds with the same name apart |
| Name | Finds the world |
| Date of the last change | The order of the list, newest first |
| "Close Minecraft first" | A world must not be read while the game has it open |
| Drop area (64 high) | Opens a world outside the game's folder |

**Map.** Map on the left, side column on the right.

| Part | Reason |
| --- | --- |
| Back arrow, Map and Preview tabs | The only way between the screens |
| Save scene (top bar, both screens) | Writes the scene file |
| Box with eight handles | Drag, move, resize |
| Two size labels on its edges | The size while dragging |
| Overworld, Nether, End | Chooses the dimension |
| Upright height scale with three handles and fields | Box top, box bottom, and the height above which the map hides blocks; the fields take exact numbers |
| X and Z under the pointer | Finds a place by its coordinates |
| Zoom, minus and plus | For those without a wheel, and shows the level |

**Preview.** The image keeps the output's shape; the queue sits in the side column.

| Part | Reason |
| --- | --- |
| Time of day strip and clock | Sets the sun; the colours show where night starts |
| Image size, samples per pixel | What the render needs |
| Add to queue | Starts or queues the render |
| Queue row: picture (112 x 63), state | Tells the renders apart |
| Progress bar with samples, on the running row only | Shows whether to wait |
| Open; cancel; up and down | The actions of a done, a running or a waiting render |
| Samples so far, "Paused while a render runs" | Says how settled the preview is and why it stopped |
