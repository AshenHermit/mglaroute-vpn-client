import { PlatformInfoSchema, ProfileSchema, SubscriptionSchema } from "@mglaroute/contracts";
import { useEffect, useState } from "react";
import { z } from "zod";
import { invoke } from "../lib/invoke";
import { ConnectionPanel } from "../features/connection-panel/ConnectionPanel";
import Servers from "../pages/Servers";
import Settings from "../pages/Settings";
import { useAppStore } from "../stores/app.store";
import { BottomNav } from "./BottomNav";
import { ServerRail } from "./ServerRail";

type BottomTab = "connect" | "servers" | "more";

/**
 * Three-zone shell. Layout/navigation only: `useBackendEvents()` stays in the
 * composition root (`App.tsx`), while durable-count hydration lives here as it
 * did on the retired Dashboard.
 */
export function AppShell() {
  const setSubscriptions = useAppStore((store) => store.setSubscriptions);
  const setProfiles = useAppStore((store) => store.setProfiles);
  const setNotice = useAppStore((store) => store.setNotice);
  const setClientVersion = useAppStore((store) => store.setClientVersion);
  const [view, setView] = useState<"servers" | "settings">("servers");
  const [previousView, setPreviousView] = useState<"servers">("servers");
  const [bottomTab, setBottomTab] = useState<BottomTab>("connect");
  // Session-only: no persisted platform state. Default desktop until the
  // one-shot native call resolves, so older hosts keep their desktop surfaces.
  const [mobile, setMobile] = useState(false);

  useEffect(() => {
    let active = true;
    void invoke("platform_info", PlatformInfoSchema)
      .then((info) => {
        if (active) setMobile(info.mobile);
      })
      .catch(() => {
        // Unknown command on older native builds: keep desktop surfaces.
      });
    void invoke("subscription_list", SubscriptionSchema.array())
      .then((rows) => {
        if (active) setSubscriptions(rows);
      })
      .catch(() => {
        // Never surface native error text: it may echo subscription URLs.
      });
    void invoke("profile_list", ProfileSchema.array())
      .then((rows) => {
        if (active) setProfiles(rows);
      })
      .catch(() => {
        // Error text may carry link data; show only a fixed, safe message.
        if (active) setNotice("Could not load servers");
      });
    void invoke("app_version", z.string())
      .then((version) => {
        if (active) setClientVersion(version);
      })
      .catch(() => {
        // No notice: native error text must never reach the UI.
      });
    return () => {
      active = false;
    };
  }, [setSubscriptions, setProfiles, setNotice, setClientVersion]);

  // Portrait nav tracks the last tap, not scroll position. `scrollIntoView` is
  // optional so jsdom (and any WebView without it) never throws on a nav tap.
  const scrollToZone = (testId: string) => {
    document.querySelector(`[data-testid="${testId}"]`)?.scrollIntoView?.({
      behavior: "smooth",
      block: "start",
    });
  };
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
  const onOpenSettings = () => {
    setView("settings");
    setBottomTab("more");
  };
  const onToggleSettings = () => {
    if (view === "settings") {
      setView(previousView);
    } else {
      setPreviousView(view as "servers");
      setView("settings");
      setBottomTab("more");
    }
  };
  const onOpenServers = () => {
    setView("servers");
    setBottomTab("servers");
  };

  return (
    <div className="flex h-[100dvh] min-h-0 w-full flex-col overflow-y-auto bg-background pt-[env(safe-area-inset-top)] pb-(--bottom-nav-bar-height) text-foreground sm:grid sm:grid-cols-[72px_minmax(0,1fr)] sm:grid-rows-[auto_minmax(0,1fr)] sm:overflow-hidden sm:pt-0 lg:grid-cols-[240px_minmax(0,1fr)_320px] lg:grid-rows-1">
      <aside
        data-testid="rail-zone"
        className="order-2 min-w-0 shrink-0 sm:col-start-1 sm:row-span-2 sm:row-start-1 sm:min-h-0 sm:w-[72px] sm:overflow-y-auto lg:w-auto lg:row-span-1 sm:px-0 px-4"
      >
        <ServerRail
          mobile={mobile}
          isSettingsOpen={view === "settings"}
          onToggleSettings={onToggleSettings}
          onOpenServers={onOpenServers}
        />
      </aside>

      <main
        data-testid="center-zone"
        className="@container order-3 min-h-0 min-w-0 shrink-0 overflow-y-auto p-4 sm:col-start-2 sm:row-start-2 sm:min-h-0 sm:overflow-y-auto sm:pb-4 lg:order-2 lg:row-start-1 lg:pr-0"
      >
        {view === "settings" ? <Settings mobile={mobile} /> : <Servers />}
      </main>

      <section
        data-testid="right-zone"
        className="@container order-1 min-w-0 shrink-0 overflow-y-auto p-4 sm:col-start-2 sm:row-start-1 sm:min-h-0 sm:overflow-visible sm:pb-0 lg:pb-4 lg:col-start-3 lg:overflow-y-auto lg:overscroll-contain"
      >
        <ConnectionPanel mobile={mobile} />
      </section>

      <BottomNav
        active={view === "settings" ? "more" : bottomTab}
        onConnect={onConnect}
        onServers={onServers}
        onMore={onOpenSettings}
      />
    </div>
  );
}

export default AppShell;
