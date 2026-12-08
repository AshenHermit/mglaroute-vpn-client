# Settings Toggle Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Make rail gear button toggle settings on sm+ screens, returning to previous view on second click.

**Architecture:** Add `previousView` state to AppShell. Replace `onOpenSettings` prop with `isSettingsOpen` + `onToggleSettings` in ServerRail. Gear button gets `aria-pressed` and active styling when settings open. Other tab clicks exit settings automatically.

**Tech Stack:** React 18, TypeScript strict, vitest, @testing-library/react.

**Spec:** docs/superpowers/specs/2026-12-08-settings-toggle-design.md

## Global Constraints

- Bottom nav unchanged — `onMore` stays non-toggle for narrow screens.
- Filter clicks (All/Favorites/Reachable) must exit settings if open.
- Session-only state, no persistence.

## Review Focus

- Rapid double-click on gear: state must not desync. Covered by Task 2 tests.
- Click filter while settings open: must show servers, not stay on settings. Covered by Task 2 tests.
- aria-pressed reflects actual state for screen readers. Covered by Task 1 tests.

---

### Task 1: ServerRail gear button accepts toggle props

**Files:**
- Modify: `apps/desktop/src/app-shell/ServerRail.tsx:43-50` (props), `99-110` (gear button)
- Test: `apps/desktop/src/app-shell/app-shell.navigation.test.tsx`

**Interfaces:**
- Consumes: `isSettingsOpen: boolean`, `onToggleSettings: () => void` (replaces `onOpenSettings`)
- Produces: updated `ServerRail` component signature

- [ ] **Step 1: Update failing tests for new prop names**

In `app-shell.navigation.test.tsx`, find all `onOpenSettings` references in ServerRail-related assertions. Tests that click the gear button should still pass after Task 2, but update any direct prop mocks if they exist.

- [ ] **Step 2: Change ServerRail props from `onOpenSettings` to `isSettingsOpen` + `onToggleSettings`**

```tsx
export function ServerRail({
  mobile,
  isSettingsOpen,
  onOpenServers,
}: {
  mobile: boolean;
  isSettingsOpen: boolean;
  onOpenServers: () => void;
}) {
```

Wait — `onToggleSettings` is also needed. Full props:

```tsx
{
  mobile: boolean;
  isSettingsOpen: boolean;
  onToggleSettings: () => void;
  onOpenServers: () => void;
}
```

- [ ] **Step 3: Update gear button to use toggle props**

Change gear button at lines 99-110:
- `onClick={onToggleSettings}` instead of `onOpenSettings`
- Add `aria-pressed={isSettingsOpen}`
- Add active class when `isSettingsOpen` (reuse `bg-muted text-primary` from RailButton active style)

- [ ] **Step 4: Run tests to verify compilation**

Run: `pnpm vitest run apps/desktop/src/app-shell/app-shell.navigation.test.tsx`
Expected: type errors until Task 2 updates AppShell.

- [ ] **Step 5: Commit**

```bash
git add apps/desktop/src/app-shell/ServerRail.tsx
git commit -m "refactor: ServerRail gear accepts toggle props"
```

### Task 2: AppShell toggle logic + exit-on-tab behavior

**Files:**
- Modify: `apps/desktop/src/app-shell/AppShell.tsx:24-25` (state), `84-92` (handlers), `100-104` (ServerRail usage)
- Test: `apps/desktop/src/app-shell/app-shell.navigation.test.tsx`

**Interfaces:**
- Consumes: `ServerRail` with `isSettingsOpen` + `onToggleSettings`
- Produces: complete toggle behavior

- [ ] **Step 1: Write failing tests for toggle behavior**

Add to `app-shell.navigation.test.tsx`:

```tsx
it("toggles settings off when rail gear clicked again", () => {
  render(<AppShell />);
  const gear = screen.getByRole("button", { name: "Open settings" });
  fireEvent.click(gear);
  expect(screen.getByRole("tab", { name: "Subscriptions" })).toBeTruthy();
  expect(gear.getAttribute("aria-pressed")).toBe("true");
  fireEvent.click(gear);
  expect(screen.queryByRole("tab", { name: "Subscriptions" })).toBeNull();
  expect(gear.getAttribute("aria-pressed")).toBe("false");
});

it("exits settings when a filter is clicked", () => {
  render(<AppShell />);
  fireEvent.click(screen.getByRole("button", { name: "Open settings" }));
  expect(screen.getByRole("tab", { name: "Subscriptions" })).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "Favorites" }));
  expect(screen.queryByRole("tab", { name: "Subscriptions" })).toBeNull();
});
```

- [ ] **Step 2: Run tests to verify they fail**

Run: `pnpm vitest run apps/desktop/src/app-shell/app-shell.navigation.test.tsx`
Expected: FAIL (toggle not implemented yet).

- [ ] **Step 3: Add `previousView` state and `onToggleSettings` handler to AppShell**

After line 24 (`const [view, setView] = ...`):
```tsx
const [previousView, setPreviousView] = useState<"servers">("servers");
```

Replace `onOpenSettings` (lines 84-88) with:
```tsx
const onToggleSettings = () => {
  if (view === "settings") {
    setView(previousView);
  } else {
    setPreviousView(view as "servers");
    setView("settings");
    setBottomTab("more");
    scrollToZone("center-zone");
  }
};
```

Update `onConnect` and `onServers` to exit settings first:
```tsx
const onConnect = () => {
  setView("servers");
  setBottomTab("connect");
  scrollToZone("right-zone");
};
const onServers = () => {
  setView("servers");
  setBottomTab("servers");
  scrollToZone("center-zone");
};
```
These already set `view("servers")` so they naturally exit settings. No change needed.

Update `onOpenServers` (called by filters):
```tsx
const onOpenServers = () => {
  setView("servers");
  setBottomTab("servers");
};
```
Already sets `view("servers")`. No change needed.

- [ ] **Step 4: Pass new props to ServerRail**

Lines 100-104, change:
```tsx
<ServerRail
  mobile={mobile}
  isSettingsOpen={view === "settings"}
  onToggleSettings={onToggleSettings}
  onOpenServers={onOpenServers}
/>
```

- [ ] **Step 5: Run tests to verify they pass**

Run: `pnpm vitest run apps/desktop/src/app-shell/app-shell.navigation.test.tsx`
Expected: PASS.

- [ ] **Step 6: Run full test suite**

Run: `pnpm test`
Expected: all green.

- [ ] **Step 7: Commit**

```bash
git add apps/desktop/src/app-shell/AppShell.tsx apps/desktop/src/app-shell/app-shell.navigation.test.tsx
git commit -m "feat: rail gear toggles settings on sm+"
```

</parameter name="content">