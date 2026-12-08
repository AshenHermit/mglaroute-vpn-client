# Responsive UI fixes Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Fix the six responsive-layout defects found on `refactor/fix-ui`: squeezed server rows and header, shared scroll region in the server list, clipped connection panel and double scrollbar at `sm`/`md`, clipped rail gear at `sm`, and squeezed Settings tab titles.

**Architecture:** The center zone is already a `@container`; panel-level breakpoints become container queries (`@min-[…]`) so behaviour follows the space the panel has, not the window. The shell keeps one scroller per zone: the center zone scrolls at every size ≥ `sm`, the connection row is `auto` height, and the server list scrolls only its rows (sticky table head). The connection panel gains a collapsed/expanded compact header at `sm`–`md` (session-only state). Star moves from rows into the details dialog.

**Tech Stack:** Tauri v2 + React 18 + TypeScript strict, Tailwind CSS v4 (`@import "tailwindcss"`, `@utility`, container queries via `@container` / `@min-[…]`), Vitest + Testing Library (jsdom).

**Spec:** `docs/superpowers/specs/2026-12-07-responsive-ui-fixes-design.md`

## Global Constraints

- Container-query thresholds (center zone is the `@container`):
  - server rows show Protocol/Address/State at `@min-[560px]`, hide them below;
  - card-header toolbar wraps below `@min-[640px]`;
  - Settings tab list is horizontal `grid-cols-5` at `@min-[500px]`, vertical list below.
- Connection panel: full card at `lg` and up and below `sm`; at `sm`–`md` a compact header row, collapsed by default, chevron toggles the facts body; open state is session-only component state (no Zustand persist, no storage).
- Star moves to `ServerDetailsDialog`; `ServerTable` no longer renders `data-testid="server-favorite"`.
- Center zone is the single scroller at `sm` and `md`; shell root stays `overflow-hidden` at `sm` and up. Connection row at `sm`/`md` is `auto` height (collapsed header) and must never overflow the grid.
- Rail at `sm` is a fixed narrow column; version and 44px gear never clip (`min-w-0`, stacked or version hidden).
- No changes to Tauri commands, contracts, SQLite, or persisted UI preferences. No new `matchMedia`/JS breakpoint hooks.
- Tests: `pnpm --filter @mglaroute/desktop test` (Vitest). Typecheck/build gate: `pnpm --filter @mglaroute/desktop build` with `NX_DAEMON='false'`.
- Keep Tailwind v4 syntax consistent with the codebase (`@min-[560px]:table-cell` style is valid v4; do not introduce a `tailwind.config.*`).

## Review Focus

- **A very narrow center zone (window ~900–1033px with `lg` rail + 320px connection column):** rows must keep name + delay + chevron and never show Protocol/Address/State or a horizontal scroller.
- **Wheel over the server list at `sm` (screenshot 5):** the list itself scrolls; the page does not show a second root scrollbar; header and table head stay visible.
- **Very tall connection facts (faulted notice + proxy port + footer) at `md`:** collapsing returns the page to normal scroll; expanding scrolls the center zone instead of clipping the panel.
- **Rail header at `sm` with a long version string (e.g. `v0.2.10-rc.1`):** the gear button stays fully visible.
- **Settings tab labels at narrow containers (`Service profiles`):** no two-line squeeze; they render as a vertical list with the full label on one line.

---

### Task 1: Server rows follow the container width; star moves to details dialog

**Files:**
- Modify: `apps/desktop/src/features/server-table/ServerTable.tsx`
- Modify: `apps/desktop/src/features/server-list/ServerDetailsDialog.tsx`
- Modify: `apps/desktop/src/pages/Servers.tsx` (details dialog props)
- Test: `apps/desktop/src/features/server-table/server-table.test.tsx`
- Test: `apps/desktop/src/features/server-list/server-details-dialog.test.tsx`

**Interfaces:**
- Consumes: nothing from earlier tasks.
- Produces:
  - `ServerTable` keeps props but `onToggleFavorite` and `favorites` are ignored for row rendering (star removed). `favorites` is still accepted so callers do not break; row name cell shows a small filled `Star` icon (`aria-hidden`, `data-testid="server-favorite-marker"`) when the id is in `favorites`.
  - `ServerDetailsDialogProps` gains `favorite: boolean` and `onToggleFavorite: () => void`; renders a `Favorite`/`Remove favorite` button (`aria-pressed`) next to `Set active`.
  - Visibility class token used by rows and header: `hidden @min-[560px]:table-cell`; colgroup token: `hidden @min-[560px]:table-column`.
  - Name cell keeps `truncate` + `title` on the `<td>` (existing test reads the `<td>`); the favorite marker sits in the trailing `<span>` next to the details chevron.

- [ ] **Step 1: Update the failing tests**

In `server-table.test.tsx`:
- Replace `it("toggles a favorite from the star without selecting the server", …)` with:

```ts
it("does not render a per-row favorite button and marks favorites inline", () => {
  render(
    <ServerTable
      profiles={[profile("p-1", 10, true, 0)]}
      favorites={["p-1"]}
      onToggleFavorite={vi.fn()}
    />,
  );
  expect(screen.queryByTestId("server-favorite")).toBeNull();
  expect(screen.getByTestId("server-favorite-marker")).toBeTruthy();
});
```

- Replace the `hiddenBelowSm` helper in `it("hides protocol and address below sm", …)` with:

```ts
const hiddenBelowContainer = (className: string) => {
  const tokens = className.split(" ");
  return tokens.includes("hidden") && tokens.includes("@min-[560px]:table-cell");
};
for (const heading of ["Protocol", "Address", "State"]) {
  expect(hiddenBelowContainer(screen.getByText(heading).className)).toBe(true);
}
expect(hiddenBelowContainer(screen.getByText("vless").className)).toBe(true);
expect(hiddenBelowContainer(screen.getByText("node.example.com").className)).toBe(true);
for (const always of ["Server", "Delay"]) {
  expect(hiddenBelowContainer(screen.getByText(always).className)).toBe(false);
}
```

- In `it("keeps long server names single-line with a title inside a scrollable table area", …)` drop the `div.overflow-x-auto` assertion (removed in Task 2) and keep the `table-fixed` + truncate + `title` + header `whitespace-nowrap` assertions.

In `server-details-dialog.test.tsx` add:

```ts
it("toggles favorite from the details dialog", () => {
  const onToggleFavorite = vi.fn();
  const { rerender } = render(
    <ServerDetailsDialog
      profile={profile}
      connected={false}
      favorite={false}
      onClose={vi.fn()}
      onSetActive={vi.fn()}
      onToggleFavorite={onToggleFavorite}
    />,
  );
  const button = screen.getByRole("button", { name: "Favorite" });
  expect(button.getAttribute("aria-pressed")).toBe("false");
  fireEvent.click(button);
  expect(onToggleFavorite).toHaveBeenCalledTimes(1);

  rerender(
    <ServerDetailsDialog
      profile={profile}
      connected={false}
      favorite
      onClose={vi.fn()}
      onSetActive={vi.fn()}
      onToggleFavorite={onToggleFavorite}
    />,
  );
  const pressed = screen.getByRole("button", { name: "Remove favorite" });
  expect(pressed.getAttribute("aria-pressed")).toBe("true");
});
```

Add `favorite={false} onToggleFavorite={vi.fn()}` to every existing `ServerDetailsDialog` render in that file.

- [ ] **Step 2: Run tests to verify they fail**

Run: `pnpm --filter @mglaroute/desktop test -- --run server-table server-details-dialog`
Expected: FAIL — `server-favorite-marker` missing, `@min-[560px]:table-cell` missing, `Favorite` button not found.

- [ ] **Step 3: Implement**

`ServerTable.tsx`:
- Replace the star `<button data-testid="server-favorite" …>` block with a conditional marker in the trailing icon span (before the details chevron; the `<td>` keeps `truncate` + `title`):

```tsx
{isFavorite && (
  <Star
    aria-hidden="true"
    data-testid="server-favorite-marker"
    className="h-3 w-3 shrink-0 text-primary"
    fill="currentColor"
  />
)}
```

- Colgroup: Protocol/Address/State `<col className="hidden @min-[560px]:table-column" …>`.
- Header + body cells for Protocol/Address/State: `hidden @min-[560px]:table-cell`.
- `onToggleFavorite` stays in the props type but is unused; remove it from the destructure and prefix the props type member with a doc comment `/** Kept for callers; favorites are toggled from the details dialog. */`.

`ServerDetailsDialog.tsx`: extend props with `favorite: boolean` and `onToggleFavorite: () => void`; in the action row render, before `Set active`:

```tsx
<Button
  variant="secondary"
  aria-label={favorite ? "Remove favorite" : "Favorite"}
  aria-pressed={favorite}
  onClick={onToggleFavorite}
>
  <Star aria-hidden="true" className="mr-2 h-4 w-4" fill={favorite ? "currentColor" : "none"} />
  {favorite ? "Favorited" : "Favorite"}
</Button>
```

(import `Star` from `lucide-react`; `components/ui/button.tsx` defines `primary | secondary | danger`, so `variant="secondary"` is correct.)

`Servers.tsx`: pass to `ServerDetailsDialog`

```tsx
favorite={detailsProfile ? favorites.includes(detailsProfile.id) : false}
onToggleFavorite={() => {
  if (detailsProfile) toggleFavorite(detailsProfile.id);
}}
```

- [ ] **Step 4: Run tests to verify they pass**

Run: `pnpm --filter @mglaroute/desktop test -- --run server-table server-details-dialog Servers`
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add apps/desktop/src/features/server-table apps/desktop/src/features/server-list/ServerDetailsDialog.tsx apps/desktop/src/pages/Servers.tsx
git commit -m "fix(ui): size server columns by container width, move star to details"
```

---

### Task 2: Server list scrolls rows only; header and table head stay

**Files:**
- Modify: `apps/desktop/src/pages/Servers.tsx`
- Modify: `apps/desktop/src/features/server-table/ServerTable.tsx`
- Test: `apps/desktop/src/pages/Servers.test.tsx`
- Test: `apps/desktop/src/features/server-table/server-table.test.tsx`

**Interfaces:**
- Consumes: Task 1 visibility tokens.
- Produces: `Servers` card root classes `flex h-full min-h-0 flex-col`; `ServerTable` root wrapper is the rows scroller (`data-testid="server-rows"`, `min-h-0 flex-1 overflow-y-auto overscroll-contain`); `TableHead` gets `sticky top-0 z-10`; no `overflow-x-auto` anywhere in the table.

- [ ] **Step 1: Write the failing tests**

In `Servers.test.tsx` add:

```ts
it("pins the card header and table head and scrolls only the rows", () => {
  act(() => {
    useAppStore.setState({ profiles: [makeProfile("p-1", 10, true, 0)] });
  });
  const { container } = render(<Servers />);
  const card = container.firstElementChild as HTMLElement;
  expect(card.className.split(" ")).toEqual(
    expect.arrayContaining(["flex", "h-full", "min-h-0", "flex-col"]),
  );
  const rows = screen.getByTestId("server-rows");
  expect(rows.className.split(" ")).toEqual(
    expect.arrayContaining(["overflow-y-auto", "min-h-0"]),
  );
  expect(rows.className).not.toContain("overflow-x-auto");
  const thead = container.querySelector("thead")!;
  expect(thead.className.split(" ")).toEqual(expect.arrayContaining(["sticky", "top-0"]));
  const header = container.querySelector("[data-slot='card-header']")!;
  expect(rows.contains(header)).toBe(false);
});
```

(Reuse the file's existing profile factory name — check the top of `Servers.test.tsx`; if it has no factory, inline the same shape as `server-table.test.tsx`'s `profile()`.)

In `server-table.test.tsx` add:

```ts
it("renders the rows in their own scroll region", () => {
  render(<ServerTable profiles={[profile("p-1", 10, true, 0)]} />);
  const region = screen.getByTestId("server-rows");
  expect(region.className.split(" ")).toContain("overflow-y-auto");
  expect(region.querySelector("table")).toBeTruthy();
  expect(screen.getByText("Delay").closest("thead")?.className).toContain("sticky");
});
```

- [ ] **Step 2: Run to verify failure**

Run: `pnpm --filter @mglaroute/desktop test -- --run Servers server-table`
Expected: FAIL — `server-rows` missing; card lacks `flex`.

- [ ] **Step 3: Implement**

`Servers.tsx`:
- Card: `<Card className="flex h-full min-h-0 min-w-0 flex-col">` (drop `grid grid-rows-[auto_auto]`).
- `CardHeader`: add `shrink-0`; toolbar container `flex flex-wrap items-center gap-3 @min-[640px]:flex-nowrap`.
- `CardContent`: `<CardContent className="flex min-h-0 min-w-0 flex-1 flex-col">`.

`ServerTable.tsx`:
- Wrapper: `<div data-testid="server-rows" className="min-h-0 w-full flex-1 overflow-y-auto [&_td]:px-2 [&_th]:px-2 @min-[560px]:[&_td]:px-3 @min-[560px]:[&_th]:px-3">`
- `<TableHead className="sticky top-0 z-10">`.

- [ ] **Step 4: Run to verify pass**

Run: `pnpm --filter @mglaroute/desktop test -- --run Servers server-table`
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add apps/desktop/src/pages/Servers.tsx apps/desktop/src/features/server-table apps/desktop/src/pages/Servers.test.tsx
git commit -m "fix(ui): scroll server rows only, pin list header"
```

---

### Task 3: Shell scroll ownership at sm/md; rail gear never clips

**Files:**
- Modify: `apps/desktop/src/app-shell/AppShell.tsx`
- Modify: `apps/desktop/src/app-shell/ServerRail.tsx`
- Test: `apps/desktop/src/app-shell/app-shell.navigation.test.tsx`

**Interfaces:**
- Consumes: nothing from earlier tasks.
- Produces: center zone carries `min-h-0 overflow-y-auto sm:overflow-y-auto`; shell root `overflow-y-auto` only below `sm` (`max-sm:overflow-y-auto`) and `sm:overflow-hidden`; right zone at `sm`/`md` has `sm:overflow-visible` (its content, the collapsed header, never scrolls) and at `lg` `lg:overflow-y-auto`; rail header row gets `min-w-0` and the version span `min-w-0 truncate`; rail header container is `flex-col items-stretch` at `sm` and row at `lg`.

- [ ] **Step 1: Update failing tests**

In `app-shell.navigation.test.tsx`, rewrite `it("uses the shell root as the portrait scroll container and a grid from sm up", …)` to:

```ts
it("scrolls the center zone from sm up and only the root on portrait", () => {
  render(<AppShell />);

  const root = screen.getByTestId("center-zone").parentElement!;
  const rootClasses = root.className.split(" ");
  expect(rootClasses).toContain("overflow-y-auto");
  expect(rootClasses).toContain("sm:overflow-hidden");
  expect(rootClasses).toContain("sm:grid");

  const centerClasses = screen.getByTestId("center-zone").className.split(" ");
  expect(centerClasses).toEqual(
    expect.arrayContaining(["min-h-0", "min-w-0", "overflow-y-auto", "sm:overflow-y-auto"]),
  );

  const rightClasses = screen.getByTestId("right-zone").className.split(" ");
  expect(rightClasses).toContain("sm:min-h-0");
  expect(rightClasses).toContain("lg:overflow-y-auto");
  expect(rightClasses).not.toContain("max-h-");
});
```

Add:

```ts
it("keeps the rail gear unclipped in the narrow sm column", () => {
  render(<AppShell />);
  const header = screen.getByTestId("rail-header");
  expect(header.className.split(" ")).toEqual(
    expect.arrayContaining(["min-w-0", "sm:flex-col", "lg:flex-row"]),
  );
  const gear = screen.getByRole("button", { name: "Open settings" });
  expect(gear.className.split(" ")).toContain("shrink-0");
});
```

- [ ] **Step 2: Run to verify failure**

Run: `pnpm --filter @mglaroute/desktop test -- --run app-shell`
Expected: FAIL — `rail-header` missing; right zone still `sm:overflow-y-auto`.

- [ ] **Step 3: Implement**

`AppShell.tsx` root: `flex h-[100dvh] min-h-0 w-full flex-col overflow-y-auto … sm:grid … sm:overflow-hidden …` (unchanged) — verify no other change is needed; center zone keeps `overflow-y-auto` + `sm:overflow-y-auto`; right zone: replace `sm:overflow-y-auto sm:overscroll-contain` with `sm:overflow-visible` and add `lg:overflow-y-auto lg:overscroll-contain`.

`ServerRail.tsx` header:

```tsx
<div data-testid="rail-header" className="flex min-w-0 items-center justify-between gap-2 sm:flex-col sm:items-stretch lg:flex-row lg:items-center">
  <h1 …>mglaroute</h1>
  {clientVersion !== null && (
    <span data-testid="client-version" className="min-w-0 truncate text-center text-xs text-muted-foreground lg:text-left">
      v{clientVersion}
    </span>
  )}
  <button … className={cn("flex min-h-11 min-w-11 shrink-0 items-center justify-center rounded-md border border-border", …)}>
```

- [ ] **Step 4: Run to verify pass**

Run: `pnpm --filter @mglaroute/desktop test -- --run app-shell`
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add apps/desktop/src/app-shell
git commit -m "fix(ui): center-zone scrolling at sm/md, unclipped rail gear"
```

---

### Task 4: Collapsible connection header at sm/md

**Files:**
- Modify: `apps/desktop/src/features/connection-panel/ConnectionPanel.tsx`
- Test: `apps/desktop/src/features/connection-panel/connection-panel.test.tsx`

**Interfaces:**
- Consumes: existing `useConnectionStore`, `useAppStore`, `connect`/`disconnect` handlers in the file.
- Produces:
  - Compact header (`data-testid="connection-compact"`, `hidden lg:hidden` → visible only at `sm`–`md`: `hidden sm:flex lg:hidden`) containing status text, active server name + latency, the same power action button (`aria-label` = `powerName`), and a toggle `button` with `aria-expanded` and `aria-label` = `Details` / `Hide details`.
  - Facts body wrapper `data-testid="connection-details"` with classes `lg:block` plus `hidden` unless expanded (so it is absent at `sm`/`md` when collapsed and always present at `lg`).
  - Full `lg` card keeps today's markup (power circle, `active-server` card, faulted alert, footer) so existing tests pass unchanged.
  - Session state: `const [expanded, setExpanded] = useState(false)`.

- [ ] **Step 1: Write the failing tests**

In `connection-panel.test.tsx` add:

```ts
it("collapses connection facts behind a chevron until expanded", async () => {
  act(() => {
    useAppStore.setState({
      profiles: [makeProfile("p-1", "node 1", "node.example.com")],
      selectedProfileId: "p-1",
    });
  });
  render(<ConnectionPanel />);

  const compact = await screen.findByTestId("connection-compact");
  expect(compact.textContent).toContain("node 1");
  const toggle = screen.getByRole("button", { name: "Details" });
  expect(toggle.getAttribute("aria-expanded")).toBe("false");
  expect(screen.getByTestId("connection-details").className.split(" ")).toContain("hidden");

  fireEvent.click(toggle);
  expect(
    screen.getByRole("button", { name: "Hide details" }).getAttribute("aria-expanded"),
  ).toBe("true");
  expect(screen.getByTestId("connection-details").className.split(" ")).not.toContain(
    "hidden",
  );
  expect(screen.getByTestId("connection-details").className.split(" ")).toContain("lg:block");
});

it("connects from the compact header", async () => {
  mockedInvoke.mockResolvedValueOnce({
    status: "connected",
    profileId: null,
    proxyPort: 10808,
  });
  render(<ConnectionPanel />);
  await screen.findByTestId("connection-compact");
  fireEvent.click(screen.getByRole("button", { name: "Connect" }));
  await waitFor(() =>
    expect(mockedInvoke).toHaveBeenCalledWith("connection_connect", expect.anything(), {
      profileId: null,
    }),
  );
});
```

- [ ] **Step 2: Run to verify failure**

Run: `pnpm --filter @mglaroute/desktop test -- --run connection-panel`
Expected: FAIL — `connection-compact` missing.

- [ ] **Step 3: Implement**

Keep the current `<Card>` and `CardContent` tree. Insert a compact header as the first child of `CardContent`:

```tsx
<div
  data-testid="connection-compact"
  className="hidden min-w-0 items-center gap-2 sm:flex lg:hidden"
>
  <span data-testid="connection-status" className="text-xs font-medium text-muted-foreground">
    {labels[state.status]}
  </span>
  <span className="min-w-0 flex-1 truncate text-sm font-semibold">
    {connectedAbsentServer
      ? "Connected server (not in list)"
      : (activeProfile?.remarks ?? activeProfile?.address ?? "No active server")}
  </span>
  <span className="shrink-0 text-xs text-muted-foreground">{latencyLabel(activeProfile)}</span>
  <Button
    aria-label={powerName}
    aria-pressed={connected}
    disabled={busy}
    onClick={() => void (connected || connecting ? disconnect() : connect())}
  >
    <Power aria-hidden="true" className="h-4 w-4" />
  </Button>
  <button
    type="button"
    aria-expanded={expanded}
    aria-label={expanded ? "Hide details" : "Details"}
    onClick={() => setExpanded((value) => !value)}
    className="inline-flex min-h-11 min-w-11 shrink-0 items-center justify-center rounded-md text-muted-foreground hover:bg-muted hover:text-foreground focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring"
  >
    <ChevronDown aria-hidden="true" className={cn("h-4 w-4 transition-transform", expanded && "rotate-180")} />
  </button>
</div>
```

Extract the existing facts markup (the `<div className="flex flex-col gap-5">` block: power circle, `active-server` card, faulted alert, footer — moved verbatim) into a local `function ConnectionBody(props)` in the same file. It takes `connected: boolean`, `connecting: boolean`, `busy: boolean`, `powerName: string`, `onPower: () => void`, `activeProfile: Profile | null`, `connectedAbsentServer: boolean`, `activeId: string | null`, `activeState: string`, `elapsedSeconds: number`, `state: ConnectionState`, `mobile: boolean` and returns that markup unchanged.

Render exactly one wrapper element (unique `data-testid`, no duplicate elements):

```tsx
<div
  data-testid="connection-details"
  className={cn("hidden lg:block", expanded && "sm:block")}
>
  <ConnectionBody … />
</div>
```

`hidden` + `lg:block` keeps `lg` always visible; `expanded && "sm:block"` shows it at `sm`/`md` only when expanded. Tests read the single element's `classList`.

Also give the compact power `<Button>` the same `ring-2 ring-primary` classes when `connected` so screenshot-1 styling stays consistent (not asserted).

- [ ] **Step 4: Run to verify pass**

Run: `pnpm --filter @mglaroute/desktop test -- --run connection-panel`
Expected: PASS (all previous cases unchanged).

- [ ] **Step 5: Commit**

```bash
git add apps/desktop/src/features/connection-panel
git commit -m "feat(ui): collapsible connection header at sm/md"
```

---

### Task 5: Settings tab list stacks vertically in narrow containers

**Files:**
- Modify: `apps/desktop/src/pages/Settings.tsx`
- Test: `apps/desktop/src/pages/settings-page.test.tsx`

**Interfaces:**
- Consumes: nothing from earlier tasks.
- Produces: `TabsList` className `grid shrink-0 gap-1 border-b border-border p-2 grid-cols-1 @min-[500px]:grid-cols-5` (mobile build: `@min-[500px]:grid-cols-4`); triggers `whitespace-nowrap text-left @min-[500px]:text-center`; Settings root adds `@container`.

- [ ] **Step 1: Update the failing test**

In `settings-page.test.tsx`, rewrite `it("shows a five-column Routing tab and renders its editor", …)` tablist assertions to:

```ts
const tablist = screen.getByRole("tablist");
expect(tablist.className.split(" ")).toEqual(
  expect.arrayContaining(["grid-cols-1", "@min-[500px]:grid-cols-5"]),
);
expect(tablist.className).not.toContain("grid-cols-4");
```

Add:

```ts
it("keeps tab labels on one line in the vertical list", () => {
  render(<AppShell />);
  fireEvent.click(screen.getByRole("button", { name: "Open settings" }));
  for (const tab of screen.getAllByRole("tab")) {
    expect(tab.className.split(" ")).toContain("whitespace-nowrap");
  }
});
```

- [ ] **Step 2: Run to verify failure**

Run: `pnpm --filter @mglaroute/desktop test -- --run settings-page`
Expected: FAIL — tablist has `grid-cols-5` only; triggers lack `whitespace-nowrap`.

- [ ] **Step 3: Implement**

`Settings.tsx`: root `<div className="@container flex h-full min-h-0 flex-col gap-3">`; `TabsList` className:

```tsx
`grid shrink-0 gap-1 border-b border-border p-2 grid-cols-1 ${mobile ? "@min-[500px]:grid-cols-4" : "@min-[500px]:grid-cols-5"}`
```

Trigger className: replace `break-words … text-center` with `whitespace-nowrap text-left @min-[500px]:text-center`.

- [ ] **Step 4: Run to verify pass**

Run: `pnpm --filter @mglaroute/desktop test -- --run settings-page`
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add apps/desktop/src/pages/Settings.tsx apps/desktop/src/pages/settings-page.test.tsx
git commit -m "fix(ui): stack settings tabs vertically in narrow containers"
```

---

### Task 6: Full suite, build, docs

**Files:**
- Modify: `AGENTS.md` (Status section note)
- Test: whole desktop suite + build

**Interfaces:**
- Consumes: Tasks 1–5.
- Produces: documented responsive behaviour in `AGENTS.md`.

- [ ] **Step 1: Run the full desktop suite**

Run: `pnpm --filter @mglaroute/desktop test`
Expected: PASS, exit code 0.

- [ ] **Step 2: Run the build gate**

Run: `$env:NX_DAEMON='false'; pnpm --filter @mglaroute/desktop build`
Expected: exit code 0 (`Cannot switch to pnpm@9` / zod annotation warnings are pre-existing).

- [ ] **Step 3: Update `AGENTS.md`**

Under Status add a short paragraph: center-panel breakpoints are container queries (560px rows, 640px toolbar, 500px Settings tabs); the server list scrolls rows only with a pinned table head; the connection panel collapses to a header at `sm`/`md` (session-only); the center zone is the single page scroller at `sm`/`md`.

- [ ] **Step 4: Commit**

```bash
git add AGENTS.md
git commit -m "docs: record responsive layout rules"
```

---

## Manual verification (operator)

Tauri window widths to check after the branch builds: 1033px (rows show name + delay only, toolbar wraps), 900px `md` (page scrolls, connection collapsed, expand works, rail gear visible), 700px `sm` (single scrollbar, wheel scrolls the list), 380px (bottom nav layout unchanged), Settings at each width (vertical tabs below 500px of container).
