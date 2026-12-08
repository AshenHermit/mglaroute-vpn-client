# Responsive UI fixes for the server list, connection panel and shell

Status: accepted

## Context

The `refactor/fix-ui` branch makes the three-zone shell responsive. Manual
passes at real window sizes found six defects. All are layout-only; no Tauri
command, contract or storage changes are involved.

Sizes quoted are Tauri window widths; the WebView content is the same width.

1. **1033px, server rows.** The header toolbar (`100 / 100`, Run test, Search,
   `100 shown`, Finished) squeezes at this width and the server name is crushed
   while Protocol/Address/State stay visible. Rows switch columns at the `sm`
   breakpoint (640px, viewport), but the center column is only ~460px wide here
   because the rail (~210px) and connection panel (320px) take the rest.
   Favorite star is a per-row icon that belongs in the details dialog.
2. **Server list overflow.** `Servers` renders one `Card` (`h-full`, rows
   `auto auto`) holding card header, table head and rows inside a single
   `overflow-x-auto` wrapper, so the header and table head scroll away with the
   rows. Scrolling must be rows-only.
3. **md (768–1023), no page scroll.** Shell is
   `grid-rows-[auto_minmax(0,1fr)] overflow-hidden`; the connection panel is a
   `shrink-0` row above the center zone. When the panel is taller than its auto
   row the grid clips it and the center zone cannot scroll; only a sliver of the
   server list is reachable. The connection panel should collapse into a
   compact header at `sm`/`md` (connect button + status + chevron) that expands
   to the full facts card, and the page must scroll like it does at `sm`.
4. **md rail.** The rail is 72px wide but its header row (version + 44px gear)
   cannot fit in 72px minus padding, so the gear is clipped.
5. **sm, double scrollbar.** Same clipping as (3) at a smaller width: the root
   becomes a scroller while the inner list scrollbar is unreachable by wheel.
6. **Settings tab titles.** `grid-cols-5` squeezes labels ("Service profiles")
   into two lines at narrow widths; below a threshold they should be a
   vertical list.

## Decision

All breakpoints that describe the **center panel** are container queries, not
viewport queries: the center zone already declares `@container`, so behaviour
follows the space the panel actually has (rail and connection panel taken out).

### Server rows (`ServerTable`)

- Table columns, in order: connect, name, star (sm and up only), details
  chevron, Protocol, Address, Delay, State.
- Visible by container width of the list wrapper:
  - `@min-[560px]`: Protocol, Address, State (today's `sm:table-cell`).
  - below 560px: connect, name, delay, chevron only. Name gets the remaining
    width and truncates with the full value in `title`.
- The existing `hidden sm:table-cell` classes are replaced by container-query
  classes; the pinned test in `server-table.test.tsx` is updated accordingly.
- Table head cells use the same visibility classes as their body cells so the
  header never shows a column whose cells are hidden.
- Favorite star: removed from rows. `onToggleFavorite` stays on the dialog
  (see below). A favorite marker may still be shown as a subtle icon in the
  name cell; it must not consume a column.

### Server list card (`Servers`)

- Card becomes `flex h-full min-h-0 flex-col` with:
  - card header (title + toolbar) — never scrolls;
  - table head — sticky at the top of the scroll region;
  - table body — the only scroll region (`overflow-y-auto`, `min-h-0`,
    `overscroll-contain`).
- Horizontal overflow: the table stays `w-full` with `min-w-0` cells; at
  narrow widths columns are hidden by (above), so no horizontal scroller is
  needed at any supported width.
- Toolbar (Run test / Search / count / Finished) uses `flex-wrap` so it moves
  to a second line below ~640px of container width instead of squeezing.
  "Finished …" may truncate but never forces the row wider.

### Connection panel (`ConnectionPanel`)

- `lg` and up: unchanged full card in the right column.
- `sm` to `md`: compact header row (state label, active server name + latency,
  primary Connect/Disconnect button, chevron). Chevron toggles an expanded
  body containing today's facts list, faulted notice and footer. Collapsed by
  default; the open state is session-only component state (no Zustand persist,
  no storage).
- Below `sm`: the connection tab keeps the full card (it is the whole page).
- Expanded state is announced with `aria-expanded` on the toggle button; the
  body is rendered only when expanded (no hidden-but-focusable content).

### Shell (`AppShell`)

- The root stops being the portrait scroll container above `sm`: the center
  zone is the single scroller at `sm` and `md`. The root keeps
  `overflow-hidden`; the center zone gets `min-h-0 overflow-y-auto`.
- At `lg` the three-column layout is unchanged and the center zone remains its
  own scroller.
- The connection panel row at `sm`/`md` is `auto` height (collapsed header),
  so it can never overflow the grid.
- Navigation tests that assert "shell root is the scroll container" are
  updated to assert the center zone.

### Rail (`ServerRail`)

- At `sm` the rail is a fixed narrow column: header shows the version stacked
  above the gear (or hides the version text and keeps the gear), both inside
  `w-full min-w-0` with `shrink-0` icons so nothing clips.
- At `lg` the header is the current horizontal row.
- Filter labels keep the current `hidden lg:inline` rule.

### Settings (`Settings`)

- The tab list uses a container query: horizontal `grid-cols-5` at wide
  containers (current look), vertical full-width list below ~500px, with
  `whitespace-nowrap` labels. Tabs content stays the scroll region as today.

### Settings pages scroll

- With the center zone as the single scroller (above), long settings content
  scrolls at `sm`/`md`. `TabsContent` keeps `overflow-y-auto` for `lg`; nested
  scrolling is avoided by giving `TabsContents` `min-h-0` only where needed.

## Out of scope

- No change to connect/probe logic, contracts, SQLite or Tauri commands.
- No new persisted UI preference (expanded connection panel is session-only).
- No TUN / anti-DPI UI work.
- No drag-and-drop or reordering of server rows.
