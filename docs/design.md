# App design

The look of the window, picked by the user from the M6 T1 mockups (decision 121). The mockups are a starting point only (decision 140). M6 T8 to T12 build the layout, T13 the finish. Sizes are in points for a 1600 x 1000 window.

## Rule

**Every part of a screen has a reason to be there.** Before adding one, write down what the user does or decides with it. No answer, no part. That excludes:

- a number or bar the user does not act on;
- the same action or fact twice on one screen;
- a heading or label over something that is already clear;
- text that describes the page, and controls for things that do not work yet;
- scrollbars inside a panel (the world list may scroll as a page).

**The window never sends anybody to the command line.** What is missing or was not found is chosen in the window, right where it says so.

**A setting is in the scene or in the app, never in both.** The scene is what belongs to one picture: world, box, camera, look, time, clouds, brightness, field of view, fog, resolution, samples. It is in the scene file, and a newly opened world starts with the usual values. The settings are what belongs to the app: path tracing, remove noise, folders, shading, water depth, updates. They stand under "Settings" and in the menu, and are the same at the next start. Opening a scene never changes a setting.

## Colours

| Use | Colour |
| --- | --- |
| Window background, field background, empty part of a track | `#1A1C1F` |
| Top bar, status bar | `#232629` |
| Side column | `#2A2D32` |
| Button, row under the pointer | `#3A3E45` |
| Chosen segment | `#4A505A` |
| Line between areas | `#454A52` |
| Border of a button or field | `#545A64` |
| Dashed border of the drop area | `#5A616B` |
| Text | `#ECEEF0` |
| Quiet text and icons | `#AAB1BA` |
| Accent: main button, render box, progress, handles, chosen tab, focus line | `#F5C542` |
| Text on the accent, dark edge around accent parts | `#1F1A08` |
| Missing, and nothing works without it; white text on it | `#D13438` |
| Map outside the render box | black at 40% |

Time of day strip: `#F2A65A` at sunrise and sunset, `#8EC5F2` by day, `#1B2440` by night.

## Type

The system's interface font (decision 120), regular and semibold.

| Size | Use |
| --- | --- |
| 28 semibold | Name of the newest world in the picker |
| 17 | World name in the picker (semibold), time of day |
| 15 | In the top bar: the world's name (semibold) and the scene's |
| 14 | Everything else; semibold for the chosen tab or segment, the main button and values in the status bar |
| 13 | End marks of the height scale, dates in the picker (15 on the newest world) |

## Measures

- Corners 3 (pictures and segments 2). No shadows.
- Top bar 48 high, status bar 36, side column 320 wide with 20 padding.
- Buttons 36 high (32 in the top bar and in queue rows), fields 34, segments 30 inside 3 padding.
- Gaps: 8 to 12 inside a group, 20 to 36 between groups.
- Render box: line 2, dark edge 1, eight square handles of 12.
- Chunk grid: a light line of 1 at the chunk's first block and a dark one of 1 before it; white at 30% and black at 40%, at 16 to 32 points per chunk 15% and 22%. Under the box.
- Icons are drawn by us: 16 x 16, line 1.6, round ends.
- Texts stand in the middle by the height of their capital letters. Lines, borders and handles sit on whole physical pixels at every display scale; the map at rest and the 3D view are drawn one to one.

## Keyboard

Everything but drawing and moving the box on the map works without a pointer.

- Tab and Shift+Tab go through the controls in reading order: top bar, side column, status bar. The focused control has a line of 2 points in the accent colour, 2 points outside its shape; a click does not show it. The "?" is the last of the top bar; after it comes the open panel's "Report a problem".
- Enter and Space press the focused button. Left and right change a segment, a tab or the time of day (5 minutes, with Shift an hour); up and down change a height or a number by 1 (with Shift by 10).
- In 3D W and S fly along the view, A and D sideways, E and Q (or Space and Shift) straight up and down, Ctrl makes it 5 times faster; with a focused button Space presses it.
- On the map and in the isometric view W, A, S and D slide the view up, left, down and right on the screen while they are held: 0.6 of its longer side a second at every zoom, with Ctrl 5 times faster. They rest while a number is typed or a menu is open. The map does not turn: north stays up.
- P takes a screenshot. Ctrl+C (Cmd+C on macOS) copies the same picture, and "Picture copied" stands in the top bar for 2 seconds; in a field it copies the text. Ctrl+F goes to "Find" on the map and the isometric view. Home goes back to the place a tab opened with; in the isometric view Q and E turn it. The wheel over the height scale moves a line by one block, with Shift by 10.
- Escape first takes the focus away, then goes back one screen. The close question keeps the focus until it is answered.

## Screens, and the reason for each part

**World picker.** The window is a wall of the worlds' own pictures, edge to edge with gaps of 4. The newest world is two rows high; the others follow by date. The pictures are as large as they can be with all worlds in view; only when there are too many does the wall scroll, as a page. A click on a picture opens the world. No headings. Both editions stand on one wall. A small picture (at most 128 pixels high; Java keeps icons of 64) is not stretched: it stands in the middle of the tile's width, 8 points under its top, at the largest whole multiple of its pixels that fits, sharp, over a strongly blurred and darkened copy of itself that fills the tile. A world without a picture has a plain tile. Above the wall is the top bar of the other screens, with the program's name at the left and "Open scene" at the right.

| Part | Reason |
| --- | --- |
| World's own picture | Tells the worlds apart, also those with the same name |
| Newest world largest; worlds too old to be opened come after all others, each group by date | It is the one most likely to be opened, so it has to be one that opens |
| Tabs "All", "Java" and "Bedrock" in the middle of the bar, only with worlds of both editions; the choice is remembered | Shows the worlds of one edition alone, for someone who has many of both. "All", because the world used last is then the first, whichever edition it is |
| Name, on the picture | Finds the world |
| Edition and date of the last change, on the picture ("Java · 16 Jun 2025"; without a date the edition alone) | One name can be in both editions; the date is the order of the wall and tells old copies from new ones |
| For Java, the version that saved the world last, after the edition ("Java 1.14.4 · 16 Jun 2025"; not known, the edition alone) | Java worlds of many versions are kept side by side |
| "Java 1.12.2 · Too old, needs 1.13" in place of the date, picture and name dimmed; a click and Enter do nothing, and the pointer brings no accent line | A world older than 1.13 cannot be read and would open as an empty map. Dropped on the window, it says what to do |
| Accent line on the picture under the pointer or with keyboard focus | Shows what a click or Enter opens |
| "Java 1.14.4 · Open in Minecraft" in the accent colour in place of the date | Only on a world the game has open: it must not be read then |
| When a name stands more than once on the wall, the time beside the date on each of these tiles and, for Java, the folder ("Java 1.16.5 · Yesterday, 21:40 · New World (1)"). Bedrock's folders have random names, so they are left out. On a narrow tile the folder is shortened at its front | Copies of one world often have the same name and picture; only time and folder tell them apart |
| Drop tile, always the last: "Drop a world, .mcworld, .zip or scene file here" | Opens a world outside the game's folder, the worlds in a file, or a scene |
| Without any world: "No worlds found in Minecraft's folders.", the button "Choose worlds folder", "or drop a world, .mcworld, .zip or scene file here" | Says where was looked and offers the way on; the folder is remembered, its worlds stand beside the game's own. A folder of Java Edition without Bedrock worlds is remembered as the Java folder |
| Error text, on the picture or the drop tile it belongs to | Says what to do next |
| "Open scene" | Opens a saved scene file: its world in 3D, with its box, camera and all that stands under "Scene". When the world is not found, the drop tile asks for its folder and keeps the scene until it is there; a scene with a setting the window has no control for is not opened, and the setting is named |
| Icon, "Lumlith" and arrow | Opens the panel below |
| Label "New version" after the name, only when there is one | Nothing is fetched or installed by itself, so it has to say that there is something. It never opens a window or a message for it |
| "Updated to version 1.0.2" or "The update did not work", beside "Open scene", for 8 seconds after an update | The window has just opened by itself; says why, and how it went |
| Label "Game not found" at the same place, before "New version", and the row "Bedrock game" or "Java folder" of the menu, "Not found, choose", both in red; only while it is so | Without its game a world cannot be drawn, so it has to be seen before one is opened. An edition is missed only when its game is not found and the wall has a world of it, so that someone with one edition sees nothing red; with no game at all it is Bedrock |

**The worlds in a file.** A `.mcworld` or `.zip` file with one world opens at once. With several, the wall shows them, with the same tiles; both editions together.

| Part | Reason |
| --- | --- |
| Back arrow and the file's name, nothing else in the bar | The way back to the own worlds, and whose worlds these are. A world opened from here goes back to this list |
| No drop tile, no tabs, no "Open scene" | The list is there to choose one world. Dropping still works |

**Panel under the name.** Closes with a click beside it or Escape.

| Part | Reason |
| --- | --- |
| Version, with "up to date" once that is known | Needed for a report of a fault, and tells whether to look for a newer one |
| "Version 1.0.2 is available" with the button "Update" | Downloads and installs it. In the portable version, and when the file could not be verified, the button is "Download" and opens the release page |
| Under it, after a failure only: "The download did not finish.", "Not enough space on drive C.", "The update could not be started." (all with "Try again"), "The file could not be verified, so it was not installed." | Says what went wrong, beside the button that leads on |
| "What's new", always there | Before an update it helps to decide, after one it tells what it brought. Shows the changes of the newest version in the panel, with an arrow back and, if there is an update, its button. Fetched only when it is opened; without internet "The changes could not be loaded." and "Try again" |
| "Earlier versions", in "What's new" | Opens GitHub, for those who skipped a version. A text too long for the window ends with "…", and the row then says "All changes and earlier versions" |
| Source code, Licence, Library licences | The licence asks for them; each opens in the browser. Left out in a build that does not know its address |
| Switch "Look for updates at start", on at the start | The only time the program goes online; whoever does not want that turns it off here |
| "Bedrock game", "Bedrock worlds" and "Java folder": "Automatic", or the chosen folder with an "x" back to it, the whole path as a hint | To choose another one, or to see and undo a choice. The Java folder holds that game and its worlds, so one is enough |
| Map cache: folder button, "Free up 243 MB", then "Empty" | The program never deletes it by itself, so its size is shown where it can be freed. The hint tells the cost: "Each map is drawn again when you next open its world" |

**Top bar of an opened world,** the same on every tab. The tabs stand in the middle while there is room, then move right; then the scene's name is shortened with "...", to about 80 points, and after it the world's. A shortened name is whole as its hint.

| Part | Reason |
| --- | --- |
| Back arrow; tabs Map, Isometric and 3D | The only way between the screens. 3D without a box makes one around the middle of the view, on the nearest land, so that nobody has to know of boxes first |
| World's name, "/", scene's name ("New scene" without a file), a small arrow down; only while there is a scene | Says what one is working on. A click opens a menu with "Save as" and "Open scene"; the hint is the file's whole path |
| Yellow dot after the scene's name, hint "Not saved" | Something would be lost. A box only drawn on the map has none until it was seen in 3D, one that 3D made has none until something under "Scene" or the box is changed or a render is started; flying alone brings none |
| "Save"; "Saved" for 2 seconds; grey while a window to save is open | Writes the scene's file, without asking once it has one. A render never writes it |
| "Open scene", only while there is no scene | The way to a saved one; with a scene it is in the menu. A scene file or a world folder dropped on the window opens too |
| "Screenshot" | Keeps the picture of the world on the screen, with the pins while "Places" is on; "Find" with its marks and the box are parts of the window and never in it. The user chooses where. Not "picture": that reads like the finished render |
| Small arrow beside "Screenshot", only on the map, hint "Save the whole map": a menu with sizes under "In view" (sharper than the screen) and "Whole map", each with its pixels | The map as one picture, larger than the screen. The pixels say what one gets. Quiet while a map is being saved and while the world's bounds are not known |
| "?" at the right end, hint "Keys and help", also F1: a panel with the keys of the tab on screen and, after a line, "Report a problem". Closes with Escape, "?" or F1 again, a click beside it, another tab | The keys cannot be seen anywhere else; a list that one looks for may stand behind an icon. The keys it lists rest while it is open |
| "Report a problem", in that panel and under the name after "Source code" | Opens a new issue on GitHub with only the version filled in, so that a fault can be told without looking for the place. Left out in a build that does not know its address |
| A magenta square, "7 blocks missing" and a small arrow, after the world's name, with a scene after "Save"; only while something drawn has no files. It counts kinds of blocks. Without room left of the tabs it is the square, the number and the arrow, and then the name is shortened | Pink spots without a word look like a fault. It says what they are, and it is not there when nothing is missing |
| Its panel: the names, the most common first, at most 12 and then "and 5 more", in groups: "Not in your game (Java 1.20.4)" with what helps under it, "Lumlith can't draw blocks from mods yet" (Bedrock: add-ons), "Lumlith doesn't know these blocks yet". Closes with Escape, the label again, a click beside it, another tab | Says which blocks are pink and what can be done. Where nothing helps, nothing is said |
| A small arrow after the world's name, on every tab: the name is a button for the panel about the world. The tabs do not move for the arrow, the names are shortened first | The arrow says that there is more behind the name |
| Its panel. "World": "Saved by", "Folder" (its last two parts), "Size", "Mods" (only with some), the chunks of each dimension, "Blocks" with their kinds, "Biomes". After a line "Drawn with": "Textures", "Folder", "Graphics card", "Lumlith". What is not known has no row; exact numbers, and "Counting, 43 %" until they are there. The count starts when the panel is first opened, and only once. Closes like the panel beside it, and never two are open | Which version saved the world and which game's textures draw it explains most of what looks wrong. The numbers are what one wants to know of a world |
| "Copy" at its end, then "Copied" | The same as text for a report of a fault, with the missing blocks. It is made to be posted: no user name, no name of the world, no seed, the user's folder as `~` |
| "Saving the map", the percent and an "x" (hint "Stop") while it is saved, on every tab; then where it was saved, or why not | Shows how long to wait while one goes on working, and stops it. In a narrow window the words go first |

**"Save changes to "Cherry house"?"** ("Save this scene?" without a file), with "Save" (Enter), "Don't save" and "Cancel" (Escape), in the middle of the darkened window: only while the yellow dot stands, before a new box, another scene, another world, an update and closing. Going back to the worlds does not ask, as the world keeps its scene until another one is opened. A cancel in the window to save, or a file that cannot be written, leaves all as it is. Unfinished renders are asked about first.

**Map.** Map on the left, side column on the right, status bar under the map.

| Part | Reason |
| --- | --- |
| Map, black where the world has nothing | The place to look around in |
| "Find", a field at the top left, also on the isometric view; "Block, biome, sign, place or X Z" while it is in use. Empty, it lists the places | One field for all that can be looked for, so nobody has to choose a kind first |
| Its list while one types: places, signs, biomes, blocks with their number, the nearest first; "3 more" where there is no room | Says what the world has before one goes there. The number tells a rare block from a common one |
| After a choice of a block: the marks on the map and a card with the number ("103 blocks"), "Group 1 of 3" and "Block 14 of 91", each with arrows, X, Y and Z, "Hide blocks above it". The rows always stand; arrows without a next are grey. Up and Down go through the groups, with Shift through the blocks. The other kinds have a card with what there is to say of them | A house of hundreds of the same block is one group, so one click leads to the next building; inside it one goes block by block. What lies under the ground is not seen until the blocks above it are hidden, so that stands beside it |
| The view flies to what was chosen: a short glide when it is near; out a little, over and in when it is far; the picture fades when it is very far. A click, drag, wheel or key ends it at once | One sees where the place lies. It keeps to a highest speed and hardly zooms, as a fast zoom makes dizzy (the user tried three speeds) |
| Pins with a name: "World spawn", "Your last position", and the places the user saved. A name that would lie over another pin or name is left out until the pointer is on its pin | The two places every world has, and those one wants to come back to |
| On a pin, right click: "Open 3D here", for a saved place also "Rename" and "Remove" | What one does with a place |
| Grey shape of the world, until its map is drawn over it | Tells land still being read from land that does not exist |
| Accent line under the top bar, while parts in view are missing | Shows whether to wait: a cut that has not reached a roof yet looks like a finished map |
| "Draw box for 3D", the main button, until the dimension has a box, then "Draw new box for 3D"; "Drag on the map" while it waits | Starts a box; any other drag moves the map |
| Box with eight handles and a grip | Resize and move; the map outside is darkened only while the box changes |
| Two size labels on its edges | The size of what will be rendered, and where the largest is reached |
| Overworld, Nether, End; only those the world has, and none when it has one | Chooses the dimension |
| Height scale: for each height, how much of the view has its top there | Shows where roofs, ground and water lie, so where to cut |
| "Hide above", "Box top" and "Box bottom": lines and fields on the scale | The height above which the map hides blocks, and the heights rendered; the fields take exact numbers. The map follows "Hide above" while it is dragged. Square handles say that the lines can be dragged: white at the left end, those of the box at the right, so that both can be taken at one height |
| "x" in the field of "Hide above", and "Show all blocks" on right click, while something is hidden | The way back to all blocks |
| "Drag the line down to look under roofs" and "Most common height in view: 62", while nothing is hidden and there is no box | Say what the line is for, what the bars are and where the ground lies, until one has used it. Left out where there is no room |
| Hint on a bar: "Height 86: 3% of the land in view" | Says what a bar stands for |
| Sun dial | The sky seen from above, north up: the direction of the dot is where the sun stands, its distance from the middle how high. Low sun shows relief, high sun shows colours |
| "Shading", "Water depth" | Off shows the plain colours of the blocks, or the ground under the water |
| "Chunk grid", off at first; dimmed while chunks are smaller than 16 points | Shows where chunks begin and end, to place a farm or to measure. "Screenshot" has the lines when they are on the screen |
| "Places", under the last switch of the map and of the isometric view, one for both; on at first, remembered | The pins stand in the way of a clean picture. Off, a place chosen in "Find" still shows its pin until its card closes, and one just saved until the next press; pictures have none |
| X, Y and Z under the pointer, and the block's name | Finds a place by its coordinates; Y tells the height to cut at; the name says what one looks at |
| Menu on right click: "Open 3D here", "Hide above this block", "Hide this block and above", "Copy coordinates", "Save this place" (then its name is typed at the pin; Escape leaves it) | Acts on the block under the pointer without a way through the side column; only entries that can act are listed |
| Minus, length bar, plus | For those without a wheel; the bar shows how long 8 to 2048 blocks are on the screen, which gives the size of things. In a narrow window the bar is left out, the buttons stay |

**Isometric.** The map's screen with another picture: the world from above at an angle of 30 degrees, path traced. Pan, zoom, dimensions, status bar and accent line are the map's; the place is shared with it.

| Part | Reason |
| --- | --- |
| The view | Shows walls, heights and light, which the map cannot; the place to find a view worth a render |
| Grey sheet on the ground, until its picture is there | Tells land still being read from no land |
| Sky colour where no land is | Belongs to the time of day |
| Time of day strip and clock, and the sun dial; only in the overworld | Sets sun, shadows and lamps; the Nether and the End have no sun |
| "Shading" | Off shows the plain colours with a fixed shade per side |
| "Look" without a heading: the looks of 3D; "Preview" at the first start, remembered apart from 3D; dimmed while "Shading" is off | How the picture is lit. "Path tracing" and "Vibrant" cost time and power, so only on request. The view is the look itself, so there is no "Show in 3D view" |
| The sample picture above it, as in 3D, but the pond seen from above; there while the height scale keeps 180 points beside it | Says what a look does before the whole view is made anew |
| Turn left, the direction one looks to ("North-west"), turn right | Shows what stands behind; the word says how the picture lies against the map. The picture spins the way the arrow points. The view swings round in 0.3 s, so that the eye can follow where each thing went |
| Height scale with "Hide above" | Opens roofs; its value is the map's |
| Arrow beside "Screenshot": "In view", "Whole map", with sizes, pixels and "About 4 min" | As on the map, in the look, side, time and cut of the view: an area that 3D cannot show, in one picture. The time decides between the sizes |
| "This part is too dense for this zoom. Zoom in." | Says why a part stays empty |

**3D.** The picture keeps the output's shape, as large as it fits; the controls of the render sit in the side column, in two tabs; a line, the button "Render" and the queue stand under both. In a low window the rows stand closer.

| Part | Reason |
| --- | --- |
| "Loading the box" and the accent line under the top bar | Shows that and how long to wait |
| "Drag to look, W A S D to fly, E and Q for up and down, Ctrl for faster", until a movement key was used once | The keys cannot be guessed |
| "Speed: 40 blocks per second", for a moment after the wheel | Shows what the wheel did |
| X, Y and Z of the camera, in whole blocks, at the left of the status bar | Says where one stands, as the map does under the pointer |
| Tabs "Scene" and "Render"; "Scene" at the start of the program, then the one used last | One column would no longer fit. "Scene" is how the picture looks, "Render" what file comes out |
| **Scene:** the sample picture, a pond at dusk with torches, 280 x 140, in the look that is chosen or under the pointer | Water, lamps and mirrors show what a look does; the same place each time, so that only the look changes. A render by Lumlith that comes with the program. Where the column is too low it stands beside the row while the pointer rests on a word |
| "Look" without a heading: "Preview", "Fancy", "Path tracing", "Vibrant"; "Path tracing" in a new scene | How the scene is lit, in the view, in the render and in the file. "Preview" is the quick light: real shadows of the sun, no noise, done in one go. "Fancy" is the light of the game: no shadows of the sun, lamps by their levels. "Vibrant" is path traced too, with the sky, water, haze and mood of the game's look of that name |
| "Show in 3D view"; remembered; dimmed with "Preview" | Whether the view shows the look itself, or the light of "Preview" while one flies and builds: the graphics card rests then. With "Preview" both are the same |
| Time of day strip and clock, in the overworld | Sets the sun; the colours show where night starts. The scene keeps the time in the other dimensions, which have no sun |
| "Clouds", in the overworld: "Off", or their height, Y 64 to 1,024, with a mark at 192 and the hint "In the game: Y 192"; at 192 in a new scene, never changes by itself | A big box is seen from far above and a tall building reaches over them: there the clouds are in the way, or wanted at another height. One row like "Fog", so the column gets no higher |
| "Purple glow", in the End, in the place of "Clouds"; on in a new scene | Whether the End's sky glows |
| "Brightness"; with "Fancy" 0 to 100 %, the setting of the game | Makes a dark place readable, or a bright one softer |
| "Fog": "Off", or the distance where nothing but fog is left, 2048 to 64 blocks | Lets the cut edge of a box melt into the sky, and gives depth. Starts "Off" in every new box. In the Nether a mark and the hint "In the game: 96 blocks" give the game's own distance, to find and set it |
| "Field of view", 30 to 110 degrees | How much of the scene the picture takes in; a wide angle for rooms, a narrow one for far buildings |
| "Blur": "Off", 1 to 100 %; "Off" in a new scene | Sets the build apart from what is before and behind it. Sharp is what stands in the middle of the picture, until "Sharp here" in the menu chose a point |
| "Sunbeams": "Off", 1 to 100 %; "Off" in a new scene; in the overworld; dimmed without path tracing | Light one can see in the air, through windows and between towers |
| "Views": a row per kept place with its name; "+" with the hint "Save this view"; a click goes there, a click on the name changes it; "Render all 3" | Several pictures of one build, and again after the build has changed. The time of day belongs to the scene, not to a view |
| **Render:** "Picture": "Normal", "360" | "360" is all around the camera in one picture, for viewers that let one look about |
| "Resolution", "Samples" | The output of this scene. "Samples" is dimmed with "Preview" and "Fancy", which have none |
| "Remove noise"; on at the first start, remembered; dimmed with "Preview" and "Fancy" | Takes the grain out of renders and of the view; off for those who clean pictures elsewhere or want the finest texture of light |
| "Save to" and the folder's name, the whole path as a hint | Chooses where renders go; remembered. Screenshots and scenes have folders of their own, so that one of them does not send the next render elsewhere |
| "File": "PNG", "PNG 16-bit", "EXR", each with a hint; remembered | For those who go on working on the picture: more steps between colours, or the whole light. The same for every scene; a screenshot stays a PNG |
| **Under both:** "About 8 s to render"; in a low window in the button, "Render, about 8 s" | The user lowers resolution or samples when it is too long |
| Render | Starts a render; more clicks make a queue |
| Queue row: picture (112 x 63), state, resolution and samples, or "Preview"; in the lowest window one line, 28 high | Tells the renders apart. The running one shows the picture so far: a wrong camera or time of day is seen after a second, not at the end |
| A click on the picture of the running one (hint "Show large"): the render in place of the 3D picture, under it "576 of 1024 samples, about 37 s left", "Finish now" and "Back to 3D" (also Escape); once done "Open" | To judge it while it runs. Nothing opens by itself. "Screenshot" and Ctrl+C take this picture then |
| "Finish now", from the first sample on | Good enough is good enough: it saves the picture as it is, and the row says how many samples it has. The "x" throws it away |
| Progress bar with samples, on the running row only | Shows whether to wait |
| Open and "Show in folder"; cancel; up and down | The actions of a done, a running or a waiting render |
| "Samples 64 of 1024", or "Paused while a render runs", with path tracing on; left out first in a narrow window | Says how settled the preview is and why it stopped |
| Menu on right click: "Turn around this block", "Sharp here", "Copy coordinates"; "Turning around 12 64 -3" while that is on | To look at one building from all sides |
| Show whole box, once the camera was moved | The way back when lost |

**Installer.** Windows draws its pages, always light; a page only where there is something to decide or to wait for. At the left a render by the user, so that one sees at once what the program makes.

| Part | Reason |
| --- | --- |
| Folder, filled in, or that of the installed version | For another drive; an update goes where the program is |
| Tick "Desktop shortcut" | A program one cannot find again is not used again |
| Progress | Shows whether to wait |
| "Lumlith is installed", "You can find it in the Start menu." | Says that it is over, and leads on |
| "Remove Lumlith? Your pictures and scenes stay.", asked by the program itself when it is removed in Windows' settings | A click there can be a mistake; says what is not lost |
| Tick "Also delete saved maps and settings (243 MB)", on | They are of no use without the program; off for those who come back |

**On every screen.** "The graphics card was reset. A running render starts again.", for 8 seconds: the window has just opened again by itself. "Renders are not finished. Close anyway?": hours of work would be lost by a click. "The map is not saved yet. Close anyway?" with "Keep saving" and "Close", for a map being saved; with unfinished renders theirs is asked and counts for both.

**While an update is downloaded** the window is dimmed and only a box in its middle works, as with the question about renders: Lumlith closes right after it, so nobody may be in the middle of a world then. With unfinished renders "Renders are not finished. Update anyway?" comes first, right after the click on "Update"; "The map is not saved yet. Update anyway?" likewise while only a map is being saved.

| Part | Reason |
| --- | --- |
| "Downloading version 1.0.2", bar, percent, "4.0 of 9.6 MB", "2.3 MB/s" | Shows whether and how long to wait, and whether the download still moves (the user's wish). The speed is the mean of the last seconds, so that it does not jump |
| "Lumlith will restart when the download is done." | Nobody is surprised when the window goes away |
| "Cancel" | The way back |
