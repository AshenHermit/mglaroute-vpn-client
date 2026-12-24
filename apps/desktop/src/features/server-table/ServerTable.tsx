import type { Profile } from "@mglaroute/contracts";
import { ChevronRight, Power, Star } from "lucide-react";
import { cn } from "../../lib/utils";
import {
  Table,
  TableBody,
  TableCell,
  TableHead,
  TableHeaderCell,
  TableRow,
} from "../../components/ui/table";

type ServerTableProps = {
  profiles: Profile[];
  /** Ids currently being probed, supplied by the probe UI. */
  testingIds?: string[];
  /**
   * Ids that already settled in the current run (session-only, supplied by the
   * probe UI). While a run is active, rows outside this set are pending.
   */
  resultIds?: string[];
  /** True while a probe cycle is active; pending rows get a placeholder. */
  probeRunning?: boolean;
  /** Session-only active target; drives the next Connect while disconnected. */
  selectedId?: string | null;
  /** Actual connected server from backend state; wins over selectedId. */
  connectedId?: string | null;
  onSelect?: (id: string) => void;
  /** UI-only favorites; never written back to a profile or an API payload. */
  favorites?: string[];
  /** Kept for callers; favorites are toggled from the details dialog. */
  onToggleFavorite?: (id: string) => void;
  onOpenDetails?: (profile: Profile) => void;
};

function isFailed(profile: Profile): boolean {
  return (
    profile.latencyMs === null || profile.latencyMs <= 0 || !profile.reachable
  );
}

const iconButtonClass =
  "inline-flex h-11 w-8 min-w-0 shrink-0 touch-manipulation items-center justify-center rounded-xl text-muted-foreground hover:bg-muted hover:text-foreground focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-offset-2 focus-visible:ring-offset-background sm:w-11";

/** Pure presentation: eligibility and reconnect decisions stay in Rust. */
export function ServerTable({
  profiles,
  testingIds,
  resultIds,
  probeRunning = false,
  selectedId,
  connectedId,
  onSelect,
  favorites = [],
  onOpenDetails,
}: ServerTableProps) {
  const testing = new Set(testingIds ?? []);
  const settled = new Set(resultIds ?? []);
  const activeId = connectedId ?? selectedId;
  const favoriteIds = new Set(favorites);
  const sorted = [...profiles].sort((left, right) => {
    const leftFailed = isFailed(left);
    const rightFailed = isFailed(right);
    if (leftFailed !== rightFailed) return leftFailed ? 1 : -1;
    if (leftFailed && rightFailed) return left.sortIndex - right.sortIndex;
    const byDelay = (left.latencyMs ?? 0) - (right.latencyMs ?? 0);
    return byDelay !== 0 ? byDelay : left.sortIndex - right.sortIndex;
  });

  return (
    <div
      data-testid="server-rows"
      className="min-h-0 w-full flex-1 overflow-y-auto [&_td]:px-2 [&_th]:px-2 @min-[640px]:[&_td]:px-3 @min-[640px]:[&_th]:px-3 rounded-xl"
    >
      <Table aria-label="Servers" className="table-fixed">
        <colgroup>
          <col className="w-14" />
          <col className="w-auto" />
          <col className="hidden @min-[640px]:table-column w-[90px]" />
          <col className="hidden @min-[640px]:table-column w-[120px]" />
          <col className="w-[64px] @min-[640px]:w-[70px]" />
          <col className="hidden @min-[640px]:table-column w-[120px] @min-[640px]:w-[120px]" />
        </colgroup>
        <TableHead className="sticky top-0 z-10 [&_th]:bg-muted">
          <TableRow className="border-none">
            <TableHeaderCell className="whitespace-nowrap rounded-tl-xl" />
            <TableHeaderCell className="whitespace-nowrap">
              Server
            </TableHeaderCell>
            <TableHeaderCell className="hidden whitespace-nowrap @min-[640px]:table-cell">
              Protocol
            </TableHeaderCell>
            <TableHeaderCell className="hidden whitespace-nowrap @min-[640px]:table-cell">
              Address
            </TableHeaderCell>
            <TableHeaderCell className="whitespace-nowrap rounded-tr-xl @min-[640px]:rounded-none">
              Delay
            </TableHeaderCell>
            <TableHeaderCell className="hidden whitespace-nowrap @min-[640px]:table-cell rounded-tr-xl">
              State
            </TableHeaderCell>
          </TableRow>
        </TableHead>
        <TableBody>
          {sorted.length === 0 ? (
            <TableRow>
              <TableCell colSpan={6} className="text-muted-foreground">
                No servers yet. Import a subscription and run a test.
              </TableCell>
            </TableRow>
          ) : (
            sorted.map((profile) => {
              const failed = isFailed(profile);
              const isTesting = testing.has(profile.id);
              // Pending in the current run: no terminal result yet, whatever
              // the persisted result was before this run started.
              const notTestedYet =
                probeRunning && !isTesting && !settled.has(profile.id);
              // Previously measured rows keep their stored availability and
              // delay while pending this run; only State marks them pending.
              const pendingWithDelay =
                notTestedYet && profile.latencyMs !== null && profile.latencyMs > 0;
              const isConnected = connectedId === profile.id;
              const isActive = activeId === profile.id;
              const isFavorite = favoriteIds.has(profile.id);
              const state = isConnected
                ? "connected"
                : isActive
                  ? "active"
                  : "inactive";
              const name = profile.remarks ?? profile.serverId;
              const label = isConnected
                ? `Connected server: ${name}`
                : isActive
                  ? `Active server: ${name}`
                  : `Set active server: ${name}`;
              const buttonClass = isConnected
                ? "border border-primary bg-primary text-primary-foreground"
                : isActive
                  ? "border border-muted-foreground bg-muted-foreground text-background"
                  : "border border-border bg-muted text-foreground";
              return (
                <TableRow
                  key={profile.id}
                  data-testid="server-row"
                  data-profile-id={profile.id}
                  data-active={isActive ? "true" : "false"}
                  className={`${isActive ? "bg-muted" : ""} ${
                    failed || (notTestedYet && !pendingWithDelay)
                      ? "opacity-60 text-muted-foreground"
                      : ""
                  }`}
                >
                  <TableCell className="px-0 text-center h-11 w-11">
                    <button
                      type="button"
                      data-testid="server-power"
                      data-profile-id={profile.id}
                      data-state={state}
                      aria-label={label}
                      onClick={() => onSelect?.(profile.id)}
                      className={cn(
                        "inline-flex h-11 w-11 touch-manipulation items-center justify-center rounded-xl focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-offset-2 focus-visible:ring-offset-background",
                        buttonClass,
                      )}
                    >
                      <Power aria-hidden="true" className="h-4 w-4" />
                    </button>
                  </TableCell>
                  <TableCell className="truncate pl-4" title={name}>
                    <div className="flex items-center justify-between gap-2">
                      <span className="min-w-0 truncate" title={name}>
                        {name}
                      </span>
                      <span className="flex shrink-0 items-center gap-1">
                        {isFavorite && (
                          <Star
                            aria-hidden="true"
                            data-testid="server-favorite-marker"
                            className="h-3 w-3 shrink-0 text-primary"
                            fill="currentColor"
                          />
                        )}
                        <button
                          type="button"
                          data-testid="server-details"
                          aria-label={`Server details: ${name}`}
                          onClick={() => onOpenDetails?.(profile)}
                          className={iconButtonClass}
                        >
                          <ChevronRight
                            aria-hidden="true"
                            className="h-4 w-4"
                          />
                        </button>
                      </span>
                    </div>
                    <div className="mt-1 flex flex-wrap items-center gap-1">
                      {(profile.tags ?? []).map((tag) => (
                        <span
                          key={tag}
                          data-testid="server-tag-chip"
                          className="rounded-full border px-2 py-0.5 text-[10px] leading-none text-muted-foreground"
                        >
                          {tag}
                        </span>
                      ))}
                      {profile.blacklisted && (
                        <span
                          data-testid="server-blacklisted-badge"
                          className="rounded-full border border-destructive/40 bg-destructive/10 px-2 py-0.5 text-[10px] leading-none text-destructive"
                        >
                          Blacklisted
                        </span>
                      )}
                    </div>
                  </TableCell>
                  <TableCell
                    className="hidden truncate @min-[640px]:table-cell"
                    title={profile.protocol ?? undefined}
                  >
                    {profile.protocol ?? "—"}
                  </TableCell>
                  <TableCell
                    className="hidden truncate @min-[640px]:table-cell"
                    title={profile.address ?? undefined}
                  >
                    {profile.address ?? "—"}
                  </TableCell>
                  <TableCell className="whitespace-nowrap">
                    {isTesting
                      ? "…"
                      : notTestedYet && !pendingWithDelay
                        ? "—"
                        : failed
                          ? "—"
                          : `${profile.latencyMs} ms`}
                  </TableCell>
                  <TableCell className="hidden whitespace-nowrap @min-[640px]:table-cell">
                    {isTesting
                      ? "Testing..."
                      : notTestedYet
                        ? "not tested yet"
                        : failed
                          ? "failed"
                          : "ok"}
                  </TableCell>
                </TableRow>
              );
            })
          )}
        </TableBody>
      </Table>
    </div>
  );
}
