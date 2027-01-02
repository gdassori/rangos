# vw-gui: motion of live views that re-tile

A proposal, in the clean Raft look. The prototype is `vw-motion.html` next to this file; the
numbers here are the ones it uses. Nothing here needs more than: move, resize and clip a
rectangle, rounded corners, flat colour with alpha, text at whole pixels.

## The one unit

`M` = `motion_ms` of `rang theme --json`: 120, or 0 with motion off. Every duration and delay
below is a multiple of `M`, so with `M` = 0 every change is at its end in the same frame. The
only times that are not multiples of `M` are the holds of a sign (2000 ms): a sign that stays
is information, not motion, and it stays with motion off too.

Easing, for everything that moves: ease-out cubic, `p(t) = 1 - (1 - t)^3`, t from 0 to 1
(`cubic-bezier(1/3, 1, 2/3, 1)`, `ease` in `view-core/src/tiles.rs`). Alpha uses the same curve. Positions and sizes
are rounded to whole pixels after the curve.

## Events

| Event | What moves | From, to | Duration | Delay, order | Tokens |
|---|---|---|---|---|---|
| Re-tile (any cause) | the rectangle of every tile whose place changes: x, y, width, height | where it is now, to its new place | 2M = 240 ms | movers in reading order of their new places (top to bottom, then left to right): the i-th starts at `min(i * M/4, M)`: 0, 30, 60, 90, 120, 120 ... ms | tile `card`, edge 1.5 px `box_line`, focus 3 px `accent` |
| The window gets another size (sway) | as re-tile | first, in the same frame as the new size: every tile's x and width are scaled by new width / old width, so that all of them are inside the new window; then the re-tile | 2M + stagger | as re-tile | as re-tile |
| A tile is added (the view's file changed) | the others re-tile; then the new tile's alpha | alpha 0 to 1, at its final place and size | re-tile, then M = 120 ms | the new tile starts when the last mover has arrived | as re-tile |
| A tile is removed | its alpha; then the others re-tile | alpha 1 to 0 | M = 120 ms, then re-tile | the re-tile starts after M | as re-tile |
| Enlarge (`z`) | the rectangle of that one tile, drawn above the others | its place, to the whole window | 2M = 240 ms | none; no other tile moves | as re-tile |
| Back (`z`) | the same tile | the whole window, to its place | 2M = 240 ms | it stays above the others until it has arrived | as re-tile |
| A source starts or stops having rows | a re-tile, if the layout gives the tile another size | | as re-tile | | |
| A row comes | the rows under it move down by one row; the new row is uncovered from its top edge (clip 0 to 26 px) | | M = 120 ms | together | sign `+` in `foreground`, bold, held 2000 ms, then alpha 1 to 0 in 2M |
| A row goes | it is covered (clip 26 to 0 px); the rows under it move up | | M = 120 ms | together | none |
| A row changes place | that row, drawn above the others, with an opaque ground (`card`, or `selected` if it is the selected row); the rows between move by one row | its old line, to its new line | 1.5M = 180 ms | together; the selection stays on its row | sign `▲` or `▼` in `foreground`, bold, held 2000 ms |
| A value changes | nothing moves: the new text replaces the old one in the same frame | | 0 | | sign `▲` `▼` or `●` as above |
| A state turns to `crashed` | nothing moves | word `started` to `crashed`, sign `✓` (outline) to `!` (filled disc), a ring of 2 px round the row, and `1 crashed` in the tile's header: all in one frame, and they stay while the state lasts | 0 | | `error` for word, disc and ring; `background` for the `!`; sign `●` in `foreground` for 2000 ms |
| A chart gets a value | every bar moves one place (18 px) to the left; the new bar grows from the ground line | height 0 to its value | M = 120 ms | together | bars `accent`, the newest `foreground`; the number beside the chart changes in the same frame |
| A log line comes | the lines move up by one line (20 px); the new one is uncovered at the bottom | | M = 120 ms | together | text `foreground`, time `muted` |
| A question (Yes / No) | nothing: it is drawn in one frame, and so is its removal | | 0 | shown only when no tile moves: if one does, it waits for the end (at most 4M) | scrim `background` at 72 %, body `card`, ring 3 px `accent`, No focused |

## The longest time

- A re-tile alone: at most 3M = 360 ms (stagger capped at M, then 2M).
- A re-tile with a tile added or removed: at most 4M = 480 ms; with one added and one removed in
  the same change at most 5M = 600 ms. This is the longest time anything may take between an event
  and rest.

## A second event while the first still moves

- Every moving number (x, y, width, height, alpha, a row's line, a bar's place) is one tween
  that can be given a new target at any time: the new tween starts from the value that is on
  the screen in that frame, with a new start time and the full duration. There is no queue of
  moves and nothing goes back to a start. The prototype's test measures 0 px of jump in y and
  height when a resize comes 100 ms into a re-tile.
- The curve has its highest speed at the start, so a new target never shows as a stop and a
  start.
- A tile that is fading in when its place changes keeps its alpha and is moved like the others.
- The exception is the width of the window: sway changes it in one frame, and the program
  cannot draw outside its window, so x and width are scaled at once (the row "the window gets
  another size"). Nothing is lost by it; the tiles are narrow for up to 3M.

## What is laid out when

The content of a tile is laid out once, for the size the tile goes to, in the frame the move
starts. While the rectangle moves it only clips that content: no text is scaled, wrapped anew
or moved inside the tile. A tile that grows uncovers content that is already in place; a tile
that shrinks shows the small layout from the first frame. Tables and lists show whole rows
only: the room for rows is rounded down to a multiple of the row height, so no line of text is
cut through when a tile is low. A chart that has less than 40 px is left out; the number
beside it stays.

Tiles are opaque and are drawn in their order in the view's file; an enlarged tile, and a
tile on its way back, is drawn last. A tile whose alpha is below 1 never lies over another
tile (it appears after the others have left its place, and goes before they come).

## Rules, and how they are met

| Rule | How |
|---|---|
| Nothing moves under the pointer because data came | while the pointer is over a tile, its data changes are held and the header says `· 2 changes waiting` in bold; they are applied when the pointer leaves. Re-tiles by the window or by `z` are the person's own doing and are not held. A re-tile because the view's file changed waits until no key or click came for one second (`view-core/src/live.rs`) |
| A button that moves cannot be pressed | while a tile's rectangle or alpha moves, its buttons are off (label in `muted`), and on again in the frame it arrives |
| A question stands still, and everything behind it | it is shown at rest; while it is open, data changes and re-tiles are held, and applied together after the answer, as one re-tile |
| No flashing above three times a second | no sign blinks: it appears once, is held 2 s and goes once. A sign on the same row starts its 2 s anew; it does not blink faster |
| Colour is never the only sign | a change has a sign (`+` `▲` `▼` `●`), a state has its word and a shape (`✓` outline, `!` filled), focus has the ring, the filled dot and the bold title |
| Motion off | `M` = 0: every rectangle, row, bar and alpha is at its end in the frame of the event; signs, words, rings and held counts are the same |

## Cost

Per frame of a re-tile: at most as many rounded rectangles as tiles (fill and edge), one clip
each, and the text of the tiles, which does not change during the move and can be kept as
drawn. Row, bar and log moves stay inside one tile. There is no blur, no soft shadow, no
scaling of text and no gradient anywhere.
