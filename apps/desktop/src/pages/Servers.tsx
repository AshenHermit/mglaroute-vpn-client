import { useMemo, useState } from "react";
import { Button } from "../components/ui/button";
import {
  Card,
  CardContent,
  CardHeader,
  CardTitle,
} from "../components/ui/card";
import { Input } from "../components/ui/input";
import { filterProfiles } from "../features/server-list/server-filter";
import { ServerDetailsDialog } from "../features/server-list/ServerDetailsDialog";
import { ServerTable } from "../features/server-table/ServerTable";
import { formatTimestamp } from "../lib/datetime";
import { commandErrorCode, invoke } from "../lib/invoke";
import { useAppStore } from "../stores/app.store";
import { useConnectionStore } from "../stores/connection.store";
import { useUiStore } from "../stores/ui.store";

export default function Servers() {
  const profiles = useAppStore((store) => store.profiles);
  const setProfiles = useAppStore((store) => store.setProfiles);
  const setNotice = useAppStore((store) => store.setNotice);
  const tested = useAppStore((store) => store.probeTested);
  const total = useAppStore((store) => store.probeTotal);
  const probeTesting = useAppStore((store) => store.probeTesting);
  const probeTestingIds = useAppStore((store) => store.probeTestingIds);
  const probeResultIds = useAppStore((store) => store.probeResultIds);
  const probeStopping = useAppStore((store) => store.probeStopping);
  const lastProbeFinishedAt = useAppStore((store) => store.lastProbeFinishedAt);
  const selectedProfileId = useAppStore((store) => store.selectedProfileId);
  const setSelectedProfileId = useAppStore(
    (store) => store.setSelectedProfileId,
  );
  const setProbeStarted = useAppStore((store) => store.setProbeStarted);
  const setProbeSettled = useAppStore((store) => store.setProbeSettled);
  const setProbeStopping = useAppStore((store) => store.setProbeStopping);
  const connection = useConnectionStore((store) => store.state);
  const setConnectionState = useConnectionStore((store) => store.setState);
  const filter = useUiStore((state) => state.filter);
  const favorites = useUiStore((state) => state.favorites);
  const toggleFavorite = useUiStore((state) => state.toggleFavorite);
  const [search, setSearch] = useState("");
  const [detailsProfileId, setDetailsProfileId] = useState<string | null>(null);
  const detailsProfile =
    profiles.find((profile) => profile.id === detailsProfileId) ?? null;

  const visibleProfiles = useMemo(() => {
    const filtered = filterProfiles(profiles, filter, favorites);
    const query = search.trim().toLowerCase();
    if (!query) return filtered;
    return filtered.filter((profile) =>
      [profile.remarks, profile.address, profile.protocol].some((value) =>
        value?.toLowerCase().includes(query),
      ),
    );
  }, [profiles, filter, favorites, search]);

  const setActive = async (profileId: string) => {
    if (connection.status !== "connected") {
      setSelectedProfileId(profileId);
      return;
    }
    try {
      const next = await invoke("connection_connect", {
        profileId,
      });
      setConnectionState(next);
      // Keep the old selection if the backend refused the switch.
      setSelectedProfileId(profileId);
    } catch (error) {
      const code = commandErrorCode(error);
      setNotice(
        code === "connection_busy"
          ? "Connection is busy. Try again in a moment."
          : "Connection failed",
      );
    }
  };

  const runProbe = async () => {
    setProbeStarted(profiles.map((profile) => profile.id));
    try {
      const result = await invoke("probe_run");
      const rows = await invoke("profile_list");
      setProfiles(rows);
      setNotice(
        result.cancelled ? "Test cancelled" : `Tested ${result.tested} servers`,
      );
    } catch (error) {
      const code = commandErrorCode(error);
      if (code === "busy" || code === "probe_busy") {
        setNotice("Another operation is in progress. Try again shortly.");
      } else if (code === "probe") {
        setNotice(
          "Server test failed. Check xray and the network, then retry.",
        );
      } else {
        setNotice("Could not run server test");
      }
    } finally {
      setProbeSettled();
    }
  };

  const stopProbe = async () => {
    // Lock the button before the invoke: one click is authoritative even if the
    // backend command is still in flight or the window is busy.
    setProbeStopping(true);
    try {
      await invoke("probe_cancel");
    } catch {
      setProbeStopping(false);
      setNotice("Could not stop server test");
    }
  };

  return (
    <Card className="flex h-full min-h-0 min-w-0 flex-col">
      <CardHeader className="min-w-0 shrink-0 flex flex-wrap">
        <div className="flex flex-wrap items-center justify-between gap-3">
          <CardTitle>Servers</CardTitle>
        </div>
        <div className="flex flex-wrap items-center gap-3">
          <div className="flex flex-wrap items-center gap-3">
            {(probeTesting || total > 0) && (
              <span className="text-xs text-muted-foreground">
                {tested} / {total}
              </span>
            )}
            <Button onClick={() => void runProbe()} disabled={probeTesting}>
              {probeTesting ? (
                <>
                  <span
                    aria-hidden="true"
                    className="mr-2 inline-block h-3 w-3 animate-spin rounded-full border-2 border-primary-foreground border-t-transparent"
                  />
                  Testing...
                </>
              ) : (
                "Run test"
              )}
            </Button>
            {probeTesting && (
              <Button
                variant="secondary"
                onClick={() => void stopProbe()}
                disabled={probeStopping}
              >
                {probeStopping ? "Stopping…" : "Stop test"}
              </Button>
            )}
          </div>
          <Input
            type="search"
            aria-label="Search servers"
            placeholder="Search servers"
            value={search}
            onChange={(event) => setSearch(event.target.value)}
            className="min-w-0 max-w-xs flex-1 hidden sm:block"
          />
          <span className="text-xs text-muted-foreground">
            {visibleProfiles.length} shown
          </span>
        </div>
        {lastProbeFinishedAt && (
          <p
            className="truncate text-xs text-muted-foreground"
            title={lastProbeFinishedAt}
          >
            Finished: {formatTimestamp(lastProbeFinishedAt)}
          </p>
        )}
      </CardHeader>
      <CardContent className="flex min-h-0 min-w-0 flex-1 flex-col">
        <ServerTable
          profiles={visibleProfiles}
          testingIds={probeTestingIds}
          resultIds={probeResultIds}
          probeRunning={probeTesting}
          selectedId={selectedProfileId}
          connectedId={connection.profileId}
          favorites={favorites}
          onToggleFavorite={toggleFavorite}
          onOpenDetails={(profile) => setDetailsProfileId(profile.id)}
          onSelect={(id) => void setActive(id)}
        />
        <ServerDetailsDialog
          profileId={detailsProfileId}
          connected={
            connection.status === "connected" &&
            detailsProfile?.id === connection.profileId
          }
          onClose={() => setDetailsProfileId(null)}
          favorite={detailsProfile ? favorites.includes(detailsProfile.id) : false}
          onToggleFavorite={() => {
            if (detailsProfile) toggleFavorite(detailsProfile.id);
          }}
          onSetActive={(id) => {
            setDetailsProfileId(null);
            void setActive(id);
          }}
        />
      </CardContent>
    </Card>
  );
}
