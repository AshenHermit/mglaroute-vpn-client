# Design: Settings Toggle (sm+)

Status: proposed

## Context

Rail gear button currently navigates one-way to settings. No way back without clicking a filter or tab. Bottom nav "More" works fine for narrow screens. Need toggle behavior on sm+ rail gear only.

## Decisions

### State: `previousView` in AppShell

- New state: `const [previousView, setPreviousView] = useState<"servers">("servers")`.
- `onToggleSettings`: if `view === "settings"` → restore `previousView`; else → save current view as `previousView`, set `view("settings")`.
- `previousView` is always `"servers"` since settings is the only alternate view. Kept generic in case more views added later.

### ServerRail props change

Replace `onOpenSettings: () => void` with:
- `isSettingsOpen: boolean`
- `onToggleSettings: () => void`

Rail gear button:
- `aria-pressed={isSettingsOpen}` (already has `aria-label="Open settings"`).
- Active style (`bg-muted text-primary`) when `isSettingsOpen` true.
- `onClick` calls `onToggleSettings` instead of `onOpenSettings`.

### Exit via other tabs

When `view === "settings"` and user clicks Connect/Servers/filter in rail:
- Set `view("servers")` first (exit settings), then apply the normal action.
- `onOpenServers` already sets `view("servers")` — no change needed there.
- `onConnect` already sets `view("servers")` — no change needed.
- Filter clicks call `onOpenServers()` which sets `view("servers")` — already exits settings.

### Bottom nav unchanged

`BottomNav` keeps `onMore={onOpenSettings}` (non-toggle) for narrow screens. On sm+ it's hidden by CSS anyway.

### Tests to update

- `app-shell.navigation.test.tsx`: tests asserting rail gear opens settings need toggle assertions (click opens, click again closes, aria-pressed flips).
- Test that clicking filter while settings open exits to servers.
- Bottom nav tests unchanged.

</parameter name="content">