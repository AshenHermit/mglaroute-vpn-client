import type { Profile } from "@mglaroute/contracts";
import { Star } from "lucide-react";
import { useState } from "react";
import { Button } from "../../components/ui/button";
import { Dialog } from "../../components/ui/dialog";
import { commandErrorCode, invoke } from "../../lib/invoke";
import { useAppStore } from "../../stores/app.store";

export type ServerDetailsDialogProps = {
  /** Only the id is retained; profile facts resolve from the live app store. */
  profileId: string | null;
  connected: boolean;
  /** UI-only favorite state from the UI store; never sent to the backend. */
  favorite: boolean;
  onClose: () => void;
  onSetActive: (id: string) => void;
  onToggleFavorite: () => void;
};

function Fact({ label, value }: { label: string; value: string }) {
  return (
    <div className="flex items-start justify-between gap-4">
      <dt className="text-muted-foreground">{label}</dt>
      <dd className="break-words text-right">{value}</dd>
    </div>
  );
}

/**
 * Read-only server facts resolved from the live profile in the app store. Never
 * render the link, credentials or raw config, and never fabricate traffic or flags.
 */
export function ServerDetailsDialog({
  profileId,
  connected,
  favorite,
  onClose,
  onSetActive,
  onToggleFavorite,
}: ServerDetailsDialogProps) {
  const profiles = useAppStore((store) => store.profiles);
  const serviceProfiles = useAppStore((store) => store.serviceProfiles);
  const setNotice = useAppStore((store) => store.setNotice);
  const refreshProfileDetails = useAppStore((store) => store.refreshProfileDetails);
  const profile = profiles.find((candidate) => candidate.id === profileId) ?? null;
  const enabledServiceCount = serviceProfiles.filter(
    (candidate) => candidate.isEnabled,
  ).length;
  const [tagInput, setTagInput] = useState("");
  const [busy, setBusy] = useState(false);

  if (!profile) return null;

  const applyUpdatedProfile = (updated: Profile) => {
    useAppStore.setState((state) => ({
      profiles: state.profiles.map((row) =>
        row.id === updated.id
          ? {
              ...row,
              tags: updated.tags,
              blacklisted: updated.blacklisted,
            }
          : row,
      ),
    }));
    refreshProfileDetails(updated.id);
  };

  const reportFailure = (error: unknown) => {
    setNotice(
      commandErrorCode(error) === "connection_busy"
        ? "Connection operation in progress"
        : "Could not update server",
      "error",
    );
  };

  const addTag = async () => {
    const tag = tagInput.trim();
    if (!tag || busy) return;
    setBusy(true);
    try {
      const updated = await invoke("server_tag_add", { id: profile.id, tag });
      applyUpdatedProfile(updated);
      setTagInput("");
    } catch (error) {
      reportFailure(error);
    } finally {
      setBusy(false);
    }
  };

  const removeTag = async (tag: string) => {
    if (busy) return;
    setBusy(true);
    try {
      const updated = await invoke("server_tag_remove", { id: profile.id, tag });
      applyUpdatedProfile(updated);
    } catch (error) {
      reportFailure(error);
    } finally {
      setBusy(false);
    }
  };

  const toggleBlacklist = async () => {
    if (busy) return;
    const desiredBlacklisted = !profile.blacklisted;
    setBusy(true);
    try {
      const updated = await invoke("server_blacklist_set", {
        id: profile.id,
        blacklisted: desiredBlacklisted,
      });
      applyUpdatedProfile(updated);
    } catch (error) {
      if (desiredBlacklisted && commandErrorCode(error) === "connection_busy") {
        // Backend commits the blacklist row before reporting a busy switch.
        // Reflect the committed flag and reload so the UI cannot show stale state.
        useAppStore.setState((state) => ({
          profiles: state.profiles.map((row) =>
            row.id === profile.id ? { ...row, blacklisted: true } : row,
          ),
        }));
        refreshProfileDetails(profile.id);
        setNotice(
          "Blacklisted; switch deferred while connection is busy",
          "error",
        );
      } else {
        reportFailure(error);
      }
    } finally {
      setBusy(false);
    }
  };

  const serviceResults = profile.serviceResults ?? [];
  const overallState =
    serviceResults.length > 0
      ? serviceResults.every((result) => result.reachable)
        ? "ok"
        : "failed"
      : profile.checkedAt
        ? profile.reachable
          ? "ok"
          : "failed"
        : "not tested yet";
  const checkedAt = profile.checkedAt
    ? new Date(profile.checkedAt).toLocaleString()
    : "—";

  return (
    <Dialog open onClose={onClose} title="Server details">
      <dl className="grid gap-2 text-sm">
        <Fact label="Name" value={profile.remarks ?? profile.serverId} />
        <Fact label="Protocol" value={profile.protocol ?? "—"} />
        <Fact label="Address" value={profile.address ?? "—"} />
        <Fact label="Port" value={profile.port === null ? "—" : String(profile.port)} />
      </dl>
      <section className="mt-4 border-t pt-4" aria-labelledby="server-availability-heading">
        <h3 id="server-availability-heading" className="font-medium">
          Availability
        </h3>
        <dl className="mt-2 grid gap-2 text-sm">
          <Fact label="State" value={overallState} />
          <Fact
            label="Delay"
            value={profile.latencyMs === null ? "—" : `${profile.latencyMs} ms`}
          />
          <Fact label="Last checked" value={checkedAt} />
        </dl>
        {enabledServiceCount === 0 && (
          <p className="mt-2 text-sm text-muted-foreground">
            No enabled service profiles
          </p>
        )}
        <div className="mt-3 grid gap-2 text-sm">
          {serviceResults.map((result) => {
            const state = result.failureCode === "not_tested" ? "not tested yet" : result.reachable ? "ok" : "failed";
            return (
              <div key={result.serviceProfileId} className="rounded-xl border px-3 py-2">
                <div className="flex flex-wrap items-center justify-between gap-2">
                  <span className="font-medium">{result.name}</span>
                  <span className="text-muted-foreground">
                    {result.latencyMs === null || result.latencyMs === undefined
                      ? "—"
                      : `${result.latencyMs} ms`}
                  </span>
                  <span>{state}</span>
                </div>
                {result.failureCode === "not_tested" && (
                  <p className="mt-1 text-xs text-muted-foreground">
                    No saved result for this service
                  </p>
                )}
                {!result.reachable && result.failureCode && result.failureCode !== "not_tested" && (
                  <div className="mt-1 flex flex-wrap gap-2 text-xs text-muted-foreground">
                    <span>{result.failureCode}</span>
                    {result.message && <span>{result.message}</span>}
                  </div>
                )}
              </div>
            );
          })}
        </div>
        <p className="mt-2 text-xs text-muted-foreground">
          Service results are from the last completed test
        </p>
      </section>
      <section className="mt-4 border-t pt-4" aria-labelledby="server-tags-heading">
        <h3 id="server-tags-heading" className="font-medium">
          Tags
        </h3>
        <div className="mt-2 flex flex-wrap items-center gap-2">
          {(profile.tags ?? []).map((tag) => (
            <span
              key={tag}
              aria-label={`Tag: ${tag}`}
              data-testid="server-tag-chip"
              className="inline-flex items-center gap-1 rounded-full border px-2 py-1 text-xs"
            >
              <span>{tag}</span>
              <button
                type="button"
                aria-label={`Remove tag ${tag}`}
                disabled={busy}
                onClick={() => void removeTag(tag)}
                className="rounded-full px-1 text-muted-foreground hover:text-foreground focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring"
              >
                ×
              </button>
            </span>
          ))}
        </div>
        <div className="mt-3 flex flex-wrap items-center gap-2">
          <input
            value={tagInput}
            onChange={(event) => setTagInput(event.target.value)}
            onKeyDown={(event) => {
              if (event.key === "Enter") void addTag();
            }}
            placeholder="Add tag"
            maxLength={64}
            className="h-9 min-w-0 flex-1 rounded-xl border border-input bg-background px-3 text-sm focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring"
          />
          <Button
            variant="secondary"
            aria-label="Add tag"
            disabled={busy || tagInput.trim().length === 0}
            onClick={() => void addTag()}
          >
            Add tag
          </Button>
        </div>
        <div className="mt-3 flex flex-wrap items-center gap-2">
          <Button
            variant="secondary"
            aria-pressed={profile.blacklisted}
            disabled={busy}
            onClick={() => void toggleBlacklist()}
          >
            {profile.blacklisted ? "Unblacklist" : "Blacklist"}
          </Button>
          {profile.blacklisted && (
            <span className="text-xs text-muted-foreground">
              Hidden from normal server filters
            </span>
          )}
        </div>
      </section>
      <div className="mt-4 flex flex-wrap items-center justify-between gap-3">
        <div>
          {connected && (
            <span className="rounded-full border border-primary/30 bg-primary/10 px-3 py-1 text-xs text-primary">
              Connected
            </span>
          )}
        </div>
        <Button
          variant="secondary"
          aria-label={favorite ? "Remove favorite" : "Favorite"}
          aria-pressed={favorite}
          onClick={onToggleFavorite}
        >
          <Star
            aria-hidden="true"
            className="mr-2 h-4 w-4"
            fill={favorite ? "currentColor" : "none"}
          />
          {favorite ? "Favorited" : "Favorite"}
        </Button>
        <Button onClick={() => onSetActive(profile.id)}>Set active</Button>
      </div>
    </Dialog>
  );
}
