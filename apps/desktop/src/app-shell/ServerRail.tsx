import { Ban, Globe, Server, Settings, Signal, Star } from "lucide-react";
import { useEffect, useState, type ReactNode } from "react";
import { invoke } from "../lib/invoke";
import { cn } from "../lib/utils";
import { useAppStore } from "../stores/app.store";
import { useUiStore } from "../stores/ui.store";
import { Card } from "@/components/ui/card";

function RailButton({
  active,
  label,
  icon,
  onClick,
}: {
  active: boolean;
  label: string;
  icon?: ReactNode;
  onClick: () => void;
}) {
  return (
    <button
      type="button"
      aria-label={label}
      aria-pressed={active}
      title={label}
      onClick={onClick}
      className={cn(
        "flex min-h-11 min-w-11 shrink-0 items-center justify-center gap-2 rounded-xl px-3 text-left text-sm text-muted-foreground",
        "sm:justify-center sm:px-0 lg:justify-start lg:px-3",
        "transition-colors hover:bg-muted hover:text-foreground",
        "focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring",
        active && "bg-muted text-primary",
      )}
    >
      {icon}
      <span className="hidden lg:inline">{label}</span>
    </button>
  );
}

/** Left navigation rail: real filters only, real durable-data counters. */
export function ServerRail({
  mobile,
  isSettingsOpen,
  onToggleSettings,
  onOpenServers,
}: {
  mobile: boolean;
  isSettingsOpen: boolean;
  onToggleSettings: () => void;
  onOpenServers: () => void;
}) {
  const subscriptions = useAppStore((store) => store.subscriptions);
  const profiles = useAppStore((store) => store.profiles);
  const serverCount = profiles.length;
  const clientVersion = useAppStore((store) => store.clientVersion);
  const filter = useUiStore((state) => state.filter);
  const setFilter = useUiStore((state) => state.setFilter);
  const [tags, setTags] = useState<string[]>([]);
  // Status text stays visible on every platform. Mobile never pays for the
  // desktop-only probe command, and anti-DPI has no actions to expose there.
  const [antiDpi, setAntiDpi] = useState(mobile ? "unsupported" : "unknown");

  useEffect(() => {
    if (mobile) {
      // No desktop-only probe on mobile; the status stays visible as the
      // fixed value every anti_dpi_* command reports.
      setAntiDpi("unsupported");
      return;
    }
    let active = true;
    void invoke("anti_dpi_status")
      .then((status) => {
        if (active) setAntiDpi(status.status);
      })
      .catch(() => {
        // Only the whitelisted `status` is rendered; never native error text.
        if (active) setAntiDpi("unsupported");
      });
    return () => {
      active = false;
    };
  }, [mobile]);

  useEffect(() => {
    let active = true;
    void invoke("server_tags_list")
      .then((nextTags) => {
        if (active) setTags(Array.isArray(nextTags) ? nextTags : []);
      })
      .catch(() => {
        // Tags are local UI affordances; no native error text in the rail.
        if (active) setTags([]);
      });
    return () => {
      active = false;
    };
  }, [profiles]);

  return (
    <Card className="flex h-full min-h-0 flex-col gap-4 bg-card p-4 sm:rounded-[0px] sm:border-y-0 sm:border-l-0">
      <div
        data-testid="rail-header"
        className="sm:flex min-w-0 items-center justify-between gap-2 sm:flex-col sm:items-stretch lg:flex-row lg:items-center hidden "
      >
        <h1 className="sr-only text-base font-semibold tracking-wide text-foreground lg:not-sr-only">
          mglaroute
        </h1>
        {clientVersion !== null && (
          <span
            data-testid="client-version"
            className="min-w-0 truncate text-center text-xs text-muted-foreground lg:text-left"
          >
            v{clientVersion}
          </span>
        )}
        <button
          type="button"
          aria-label="Open settings"
          aria-pressed={isSettingsOpen}
          onClick={onToggleSettings}
          className={cn(
            "flex min-h-11 min-w-11 shrink-0 items-center justify-center rounded-xl border border-border",
            "text-muted-foreground hover:bg-muted hover:text-foreground",
            "focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring",
            isSettingsOpen && "bg-muted text-primary",
          )}
        >
          <Settings aria-hidden="true" className="h-5 w-5" />
        </button>
      </div>

      <nav aria-label="Server filters" className="flex flex-row gap-1 sm:flex-col">
        <RailButton
          active={filter.kind === "all"}
          label="All servers"
          icon={<Server aria-hidden="true" className="h-5 w-5 shrink-0" />}
          onClick={() => {
            setFilter({ kind: "all" });
            onOpenServers();
          }}
        />
        <RailButton
          active={filter.kind === "favorites"}
          label="Favorites"
          icon={<Star aria-hidden="true" className="h-5 w-5 shrink-0" />}
          onClick={() => {
            setFilter({ kind: "favorites" });
            onOpenServers();
          }}
        />
        <RailButton
          active={filter.kind === "reachable"}
          label="Reachable only"
          icon={<Signal aria-hidden="true" className="h-5 w-5 shrink-0" />}
          onClick={() => {
            setFilter({ kind: "reachable" });
            onOpenServers();
          }}
        />

        <h2 className="sr-only mt-4 px-3 text-xs font-medium uppercase tracking-wide text-muted-foreground lg:not-sr-only">
          By subscription
        </h2>
        {subscriptions.map((subscription) => (
          <RailButton
            key={subscription.id}
            active={
              filter.kind === "subscription" && filter.subscriptionId === subscription.id
            }
            label={subscription.name}
            icon={<Globe aria-hidden="true" className="h-5 w-5 shrink-0" />}
            onClick={() => {
              setFilter({ kind: "subscription", subscriptionId: subscription.id });
              onOpenServers();
            }}
          />
        ))}

        <RailButton
          active={filter.kind === "blacklisted"}
          label="Blacklisted"
          icon={<Ban aria-hidden="true" className="h-5 w-5 shrink-0" />}
          onClick={() => {
            setFilter({ kind: "blacklisted" });
            onOpenServers();
          }}
        />

        <h2 className="sr-only mt-4 px-3 text-xs font-medium uppercase tracking-wide text-muted-foreground lg:not-sr-only">
          By tag
        </h2>
        <div className="flex flex-row flex-wrap gap-1 px-1 sm:flex-col">
          {tags.map((tag) => (
            <button
              key={tag}
              type="button"
              aria-label={`Tag: ${tag}`}
              aria-pressed={filter.kind === "tag" && filter.tag === tag}
              title={tag}
              onClick={() => {
                setFilter({ kind: "tag", tag });
                onOpenServers();
              }}
              className={cn(
                "flex min-h-11 min-w-11 items-center justify-center gap-1 rounded-xl px-3 text-left text-sm text-muted-foreground",
                "sm:justify-center sm:px-0 lg:justify-start lg:px-3",
                "transition-colors hover:bg-muted hover:text-foreground",
                "focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring",
                filter.kind === "tag" && filter.tag === tag && "bg-muted text-primary",
              )}
            >
              <span className="text-xs">#</span>
              <span className="truncate">{tag}</span>
            </button>
          ))}
        </div>
      </nav>

      <div className="mt-auto hidden flex-col gap-2 pt-3 text-xs text-muted-foreground sm:hidden lg:flex">
        <div className="flex items-center justify-between gap-2">
          <span>Subscriptions</span>
          <span data-testid="subscription-count">{subscriptions.length}</span>
        </div>
        <div className="flex items-center justify-between gap-2">
          <span>Servers</span>
          <span data-testid="server-count">{serverCount}</span>
        </div>
        <div className="flex items-center justify-between gap-2">
          <span>Anti-DPI</span>
          <span data-testid="anti-dpi-status">{antiDpi}</span>
        </div>
      </div>
    </Card>
  );
}
