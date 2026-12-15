import { EVENTS, type ProbeResult, type ProbeServerEventInput, type Profile, type ServiceProfile, type Settings, type Subscription, type UpdateInfo, type UpdateProgressEvent, ConnectionStateSchema, ProbeServerEventSchema, UpdateProgressEventSchema, ProbeResultSchema } from "@mglaroute/contracts";
import { listen } from "@tauri-apps/api/event";
import { useEffect } from "react";
import { create } from "zustand";
import { invoke } from "../lib/invoke";

/**
 * UI/session state only. Nothing here is persisted: subscriptions, profiles,
 * settings and test results are durable data owned by the Rust commands.
 */
export type NoticeVariant = "info" | "success" | "error" | "loading";

export type ListSetter<T> = (value: T[] | ((current: T[]) => T[])) => void;

export type AppStore = {
  subscriptions: Subscription[];
  serviceProfiles: ServiceProfile[];
  profiles: Profile[];
  settings: Settings | null;
  probeTested: number;
  probeTotal: number;
  probeTesting: boolean;
  probeTestingIds: string[];
  /**
   * Ids that already delivered a terminal `probe-server` result in the
   * current run. Session-only: cleared on start and on settle, never persisted.
   */
  probeResultIds: string[];
  probeCancelled: boolean;
  /** One click is enough: the stop request is sent and the button locks. */
  probeStopping: boolean;
  lastProbeFinishedAt: string | null;
  /** Per-profile terminal probe count used to reject stale detail responses. */
  profileProbePatchSequences: Record<string, number>;
  notice: string | null;
  noticeVariant: NoticeVariant;
  noticeSeq: number;
  selectedProfileId: string | null;
  update: UpdateInfo | null;
  updateInstalling: boolean;
  updateProgress: UpdateProgressEvent | null;
  clientVersion: string | null;
  setSubscriptions: (subscriptions: Subscription[]) => void;
  setServiceProfiles: ListSetter<ServiceProfile>;
  setProfiles: (profiles: Profile[]) => void;
  setSettings: (settings: Settings) => void;
  setProbeProgress: (tested: number, total: number) => void;
  setProbeServer: (event: ProbeServerEventInput) => void;
  setProbeStarted: (ids: string[]) => void;
  setProbeSettled: () => void;
  setProbeCancelled: () => void;
  setProbeStopping: (stopping: boolean) => void;
  setProbeFinished: (result: ProbeResult) => void;
  refreshProfileDetails: (profileId?: string) => void;
  setNotice: (notice: string | null, variant?: NoticeVariant) => void;
  setSelectedProfileId: (id: string | null) => void;
  setUpdate: (update: UpdateInfo | null) => void;
  setUpdateInstalling: (installing: boolean) => void;
  setUpdateProgress: (progress: UpdateProgressEvent | null) => void;
  setClientVersion: (version: string | null) => void;
};

/**
 * Patch a row from a terminal probe event. The DB is written only after the
 * whole cycle, so waiting for `profile_list` would leave the table stale.
 * Every enabled service must report a fresh result; missing results are not a
 * pass. Shared by mass and current-scope events.
 */
function patchProbeRow(state: AppStore, event: ProbeServerEventInput): Profile[] {
  const latencyMs = event.status === "done" ? event.latencyMs : null;
  const enabledServiceIds = new Set(
    state.serviceProfiles.filter((profile) => profile.isEnabled).map((profile) => profile.id),
  );
  const reportedIds = new Set(event.serviceResults.map((result) => result.serviceProfileId));
  const allServicesReported = [...enabledServiceIds].every((id) => reportedIds.has(id));
  const reachable =
    event.status === "done" &&
    allServicesReported &&
    event.serviceResults.every((result) => result.reachable);
  return state.profiles.map((profile) =>
    profile.id === event.profileId ? { ...profile, latencyMs, reachable } : profile,
  );
}

function withTerminalSequence(
  sequences: Record<string, number>,
  profileId: string,
): Record<string, number> {
  return { ...sequences, [profileId]: (sequences[profileId] ?? 0) + 1 };
}

function isTerminalProbe(status: ProbeServerEventInput["status"]): boolean {
  return status === "done" || status === "failed";
}

export const useAppStore = create<AppStore>((set, get) => ({
  subscriptions: [],
  serviceProfiles: [],
  profiles: [],
  settings: null,
  probeTested: 0,
  probeTotal: 0,
  probeTesting: false,
  probeTestingIds: [],
  probeResultIds: [],
  probeCancelled: false,
  probeStopping: false,
  lastProbeFinishedAt: null,
  profileProbePatchSequences: {},
  notice: null,
  noticeVariant: "info",
  noticeSeq: 0,
  // Session-only: which server the next Connect targets. Never persisted.
  selectedProfileId: null,
  update: null,
  updateInstalling: false,
  updateProgress: null,
  clientVersion: null,
  setSubscriptions: (subscriptions) => set({ subscriptions }),
  setServiceProfiles: (value) =>
    set((state) => ({
      serviceProfiles:
        typeof value === "function" ? value(state.serviceProfiles) : value,
    })),
  setProfiles: (profiles) => set({ profiles }),
  setSettings: (settings) => set({ settings }),
  setProbeProgress: (probeTested, probeTotal) => set({ probeTested, probeTotal }),
  setProbeServer: (event) => {
    set((state) => {
      // Current-server probes are silent run-wise: they patch only their own
      // row and never mark other rows pending or start a mass run.
      if (event.scope === "current") {
        if (!isTerminalProbe(event.status)) return {};
        return {
          profiles: patchProbeRow(state, event),
          profileProbePatchSequences: withTerminalSequence(
            state.profileProbePatchSequences,
            event.profileId,
          ),
        };
      }
      const ids = new Set(state.probeTestingIds);
      const resultIds = new Set(state.probeResultIds);
      if (event.status === "testing") {
        // First `testing` row of a run starts it: clear a stale cancellation
        // left by a previous stopped cycle (also covers backend auto-test).
        const starting = ids.size === 0;
        ids.add(event.profileId);
        return {
          probeTestingIds: [...ids],
          // A `testing` event for a run with no highlights left (auto-test or
          // a second cycle) also starts a fresh result set.
          ...(starting && resultIds.size > 0 ? { probeResultIds: [] } : {}),
          probeTesting: true,
          ...(starting && state.probeCancelled ? { probeCancelled: false } : {}),
        };
      }
      ids.delete(event.profileId);
      // Row highlights are independent from the run itself: with concurrency 1
      // the last id can be gone while `probe_run` is still pending. Only
      // `setProbeSettled` / `probe-finished` end the run; a terminal row event
      // must not re-enable Run mid-cycle.
      const highlight = { probeTestingIds: [...ids] };
      // A stop has no sample: keep the row values from the last real result.
      if (event.status === "cancelled") return highlight;
      // This row settled in the current run: it no longer shows the pending
      // "not tested yet" placeholder, whatever its previous persisted result.
      resultIds.add(event.profileId);
      return {
        ...highlight,
        probeResultIds: [...resultIds],
        profiles: patchProbeRow(state, event),
        profileProbePatchSequences: withTerminalSequence(
          state.profileProbePatchSequences,
          event.profileId,
        ),
      };
    });
    if (event.scope === "current" && isTerminalProbe(event.status)) {
      get().refreshProfileDetails(event.profileId);
    }
  },
  setProbeStarted: (ids) =>
    set({
      // Optimistic start: spinner and Stop button appear on click, but row
      // highlights come only from `probe-server` `testing` events so they
      // reflect the servers actually being probed at any concurrency value.
      // `runProbe` clears this state in `finally` on every exit path.
      probeTesting: true,
      probeTestingIds: [],
      probeResultIds: [],
      probeCancelled: false,
      probeTested: 0,
      probeTotal: ids.length,
    }),
  // The invoke promise is the authoritative end of a manual run: a fast
  // failure may emit no terminal `probe-server` event at all. Keep backend
  // `probeFinished` responsible for `probeCancelled`/`lastProbeFinishedAt`.
  setProbeSettled: () =>
    set({ probeTesting: false, probeTestingIds: [], probeResultIds: [], probeStopping: false }),
  setProbeCancelled: () => set({ probeCancelled: true }),
  setProbeStopping: (probeStopping) => set({ probeStopping }),
  setProbeFinished: (result) => {
    set({
      probeTesting: false,
      probeTestingIds: [],
      probeResultIds: [],
      probeStopping: false,
      probeCancelled: result.cancelled,
      lastProbeFinishedAt: result.finishedAt,
    });
    get().refreshProfileDetails();
  },
  refreshProfileDetails: (profileId) => {
    const sequenceSnapshot = { ...get().profileProbePatchSequences };
    invoke("profile_list")
      .then((rows) => {
        const freshById = new Map(rows.map((row) => [row.id, row]));
        set((state) => ({
          profiles: state.profiles.map((row) => {
            if (profileId && row.id !== profileId) return row;
            const fresh = freshById.get(row.id);
            if (!fresh) return row;
            const sequence = state.profileProbePatchSequences[row.id] ?? 0;
            if ((sequenceSnapshot[row.id] ?? 0) !== sequence) return row;
            const detailFields = {
              checkedAt: fresh.checkedAt,
              serviceResults: fresh.serviceResults ?? [],
            };
            return sequence > 0
              ? { ...row, ...detailFields }
              : {
                  ...row,
                  latencyMs: fresh.latencyMs,
                  reachable: fresh.reachable,
                  ...detailFields,
                };
          }),
        }));
      })
      .catch(() => {
        // Never log native error text: it can echo link data.
      });
  },
  setNotice: (notice, variant = "info") =>
    set((state) => ({
      notice,
      noticeVariant: variant,
      noticeSeq: state.noticeSeq + 1,
    })),
  setSelectedProfileId: (selectedProfileId) => set({ selectedProfileId }),
  setUpdate: (update) => set({ update }),
  setUpdateInstalling: (updateInstalling) => set({ updateInstalling }),
  setUpdateProgress: (updateProgress) => set({ updateProgress }),
  setClientVersion: (clientVersion) => set({ clientVersion }),
}));

/** Subscribe to backend progress events. Payloads are validated before use. */
export function useBackendEvents(): void {
  const setProbeProgress = useAppStore((store) => store.setProbeProgress);
  const setProbeServer = useAppStore((store) => store.setProbeServer);
  const setProbeCancelled = useAppStore((store) => store.setProbeCancelled);
  const setProbeFinished = useAppStore((store) => store.setProbeFinished);
  const setSubscriptions = useAppStore((store) => store.setSubscriptions);
  const setProfiles = useAppStore((store) => store.setProfiles);
  const setNotice = useAppStore((store) => store.setNotice);
  const setSelectedProfileId = useAppStore((store) => store.setSelectedProfileId);
  const setUpdateProgress = useAppStore((store) => store.setUpdateProgress);

  useEffect(() => {
    let active = true;
    const cleanups: Array<() => void> = [];

    const subscribe = (event: string, handler: (payload: unknown) => void) => {
      try {
        void listen(event, (received) => {
          if (active) handler(received.payload);
        }).then(
          (stop) => {
            if (active) cleanups.push(stop);
            else stop();
          },
          () => {
            // Never log native error text: it can echo subscription URLs.
          },
        );
      } catch {
        // No Tauri host (e.g. unit test); events stay inert.
      }
    };

    subscribe(EVENTS.probeProgress, (payload) => {
      const progress = payload as { tested?: unknown; total?: unknown };
      if (typeof progress?.tested === "number" && typeof progress.total === "number") {
        setProbeProgress(progress.tested, progress.total);
      }
    });

    subscribe(EVENTS.probeServer, (payload) => {
      const parsed = ProbeServerEventSchema.safeParse(payload);
      if (parsed.success) setProbeServer(parsed.data);
    });

    subscribe(EVENTS.probeCancelled, () => {
      setProbeCancelled();
    });

    subscribe(EVENTS.probeFinished, (payload) => {
      const parsed = ProbeResultSchema.safeParse(payload);
      if (parsed.success) {
        setProbeFinished(parsed.data);
        if (parsed.data.cancelled) setNotice("Test cancelled");
      }
    });

    subscribe(EVENTS.connectionState, (payload) => {
      const parsed = ConnectionStateSchema.safeParse(payload);
      if (
        parsed.success &&
        parsed.data.status === "connected" &&
        parsed.data.profileId !== null
      ) {
        setSelectedProfileId(parsed.data.profileId);
      }
    });

    subscribe(EVENTS.updateProgress, (payload) => {
      const parsed = UpdateProgressEventSchema.safeParse(payload);
      if (parsed.success) setUpdateProgress(parsed.data);
    });

    subscribe(EVENTS.subscriptionRefreshed, (payload) => {
      const result = payload as {
        added?: unknown;
        updated?: unknown;
        absent?: unknown;
        badLines?: unknown;
      };
      if (
        typeof result?.added === "number" &&
        typeof result.updated === "number" &&
        typeof result.absent === "number" &&
        typeof result.badLines === "number"
      ) {
        setNotice(
          `Refresh complete: ${result.added} added, ${result.updated} updated, ${result.absent} absent, ${result.badLines} bad lines`,
        );
        // Re-fetch so status badges (e.g. error) and newly imported servers
        // appear without a page remount or a full restart.
        void invoke("subscription_list")
          .then((rows) => {
            if (active) setSubscriptions(rows);
          })
          .catch(() => {
            // Never log native error text: it can echo subscription URLs.
          });
        void invoke("profile_list")
          .then((rows) => {
            if (active) setProfiles(rows);
          })
          .catch(() => {
            // Never log native error text: it can echo link data.
          });
      }
    });

    return () => {
      active = false;
      cleanups.forEach((stop) => stop());
    };
  }, [
    setProbeProgress,
    setProbeServer,
    setProbeCancelled,
    setProbeFinished,
    setSubscriptions,
    setProfiles,
    setNotice,
    setSelectedProfileId,
    setUpdateProgress,
  ]);
}
