import { Star } from "lucide-react";
import { Button } from "../../components/ui/button";
import { Dialog } from "../../components/ui/dialog";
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
  const profile = profiles.find((candidate) => candidate.id === profileId) ?? null;
  const enabledServiceCount = serviceProfiles.filter(
    (candidate) => candidate.isEnabled,
  ).length;

  if (!profile) return null;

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
