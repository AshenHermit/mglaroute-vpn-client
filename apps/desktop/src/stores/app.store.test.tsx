import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { Profile, Subscription, UpdateInfo } from "@mglaroute/contracts";

vi.mock("../lib/invoke", () => ({ invoke: vi.fn() }));
vi.mock("@tauri-apps/api/event", () => ({
  listen: vi.fn(() => Promise.resolve(() => {})),
}));

import { listen } from "@tauri-apps/api/event";
import App from "../App";
import { invoke } from "../lib/invoke";
import Servers from "../pages/Servers";
import { useAppStore } from "./app.store";

const mockedInvoke = vi.mocked(invoke);
const mockedListen = vi.mocked(listen);

function subscription(id: string, status: Subscription["status"]): Subscription {
  return {
    id,
    name: `Feed ${id}`,
    url: `https://secret.example/${id}`,
    enabled: true,
    status,
    autoRefetchMinutes: 60,
    lastFetchedAt: null,
    lastError: null,
    userAgent: null,
    requestHeaders: null,
    sort: 0,
    createdAt: "2026-11-24T00:00:00Z",
    updatedAt: "2026-11-24T00:00:00Z",
  };
}

const activeFeed = subscription("sub-1", "active");
const errorFeed = subscription("sub-1", "error");

const server: Profile = {
  id: "p-1",
  subscriptionId: "sub-1",
  serverId: "p-1",
  link: "vless://secret@node.example.com:443",
  remarks: "node 1",
  protocol: "vless",
  address: "node.example.com",
  port: 443,
  rawConfig: "{}",
  present: true,
  latencyMs: null,
  reachable: false,
  checkedAt: null,
  sortIndex: 0,
  createdAt: "2026-11-24T00:00:00Z",
  updatedAt: "2026-11-24T00:00:00Z",
  tags: [],
  blacklisted: false,
};

const importedServer: Profile = {
  ...server,
  id: "p-2",
  serverId: "p-2",
  remarks: "node 2",
};

function eventHandler(event: string) {
  return mockedListen.mock.calls.find(([name]) => name === event)?.[1];
}

const eventServiceResult = {
  serviceProfileId: "svc-1",
  reachable: true,
  latencyMs: 18,
  failureCode: null,
  message: null,
};

describe("app store backend events", () => {
  afterEach(cleanup);

  beforeEach(() => {
    vi.clearAllMocks();
    useAppStore.setState({
      subscriptions: [],
      serviceProfiles: [],
      profiles: [server],
      settings: null,
      probeTested: 0,
      probeTotal: 0,
      lastProbeFinishedAt: null,
      probeTesting: false,
      probeTestingIds: [],
      probeResultIds: [],
      probeCancelled: false,
      profileProbePatchSequences: {},
      notice: null,
      selectedProfileId: null,
      update: null,
      updateInstalling: false,
      updateProgress: null,
    });
    let subscriptionListCalls = 0;
    let profileListCalls = 0;
    mockedInvoke.mockImplementation(async (command) => {
      if (command === "subscription_list") {
        subscriptionListCalls += 1;
        return (subscriptionListCalls === 1 ? [activeFeed] : [errorFeed]) as never;
      }
      if (command === "profile_list") {
        profileListCalls += 1;
        return (profileListCalls === 1 ? [server] : [importedServer]) as never;
      }
      if (command === "probe_cancel") return true as never;
      if (command === "anti_dpi_status") return { status: "unsupported" } as never;
      if (command === "connection_status") {
        return { status: "disconnected", profileId: null, proxyPort: null } as never;
      }
      throw new Error(`unexpected command ${command}`);
    });
  });

  it("subscription_refreshed_event_reloads_list", async () => {
    render(<App />);

    await waitFor(() =>
      expect(
        mockedInvoke.mock.calls.filter(([command]) => command === "subscription_list"),
      ).toHaveLength(1),
    );
    expect(useAppStore.getState().subscriptions[0]?.status).toBe("active");

    const handler = mockedListen.mock.calls.find(
      ([event]) => event === "subscription-refreshed",
    )?.[1];
    expect(handler).toBeTypeOf("function");

    act(() => {
      handler?.({
        payload: {
          subscriptionId: "sub-1",
          added: 1,
          updated: 0,
          absent: 0,
          badLines: 0,
        },
      } as never);
    });

    await waitFor(() =>
      expect(
        mockedInvoke.mock.calls.filter(([command]) => command === "subscription_list"),
      ).toHaveLength(2),
    );
    await waitFor(() =>
      expect(useAppStore.getState().subscriptions[0]?.status).toBe("error"),
    );
  });

  it("subscription_refreshed_event_reloads_profiles", async () => {
    render(<App />);

    await waitFor(() =>
      expect(
        mockedInvoke.mock.calls.filter(([command]) => command === "profile_list"),
      ).toHaveLength(1),
    );

    const handler = eventHandler("subscription-refreshed");
    expect(handler).toBeTypeOf("function");

    act(() => {
      handler?.({
        payload: {
          subscriptionId: "sub-1",
          added: 1,
          updated: 0,
          absent: 0,
          badLines: 0,
        },
      } as never);
    });

    await waitFor(() =>
      expect(
        mockedInvoke.mock.calls.filter(([command]) => command === "profile_list"),
      ).toHaveLength(2),
    );
    expect(useAppStore.getState().profiles[0]?.remarks).toBe("node 2");
  });

  it("merges authoritative details after mass finish without replacing fast-patched row state", async () => {
    const freshResult = {
      ...eventServiceResult,
      name: "Fresh",
      checkedAt: "2026-12-11T00:00:00Z",
    };
    const stale: Profile = {
      ...server,
      serviceResults: [{ ...freshResult, name: "Stale", checkedAt: "2026-12-10T00:00:00Z" }],
      checkedAt: "2026-12-10T00:00:00Z",
    };
    const fresh: Profile = {
      ...stale,
      latencyMs: 99,
      reachable: false,
      checkedAt: "2026-12-11T00:00:00Z",
      serviceResults: [freshResult],
    };
    mockedInvoke.mockImplementation(async (command) => {
      if (command === "profile_list") return [fresh] as never;
      return undefined as never;
    });
    act(() => {
      useAppStore.setState({ profiles: [stale] });
      useAppStore.getState().setProbeServer({
        profileId: "p-1",
        status: "done",
        latencyMs: 21,
        serviceResults: [eventServiceResult],
      });
      useAppStore.getState().setProbeFinished({
        tested: 1,
        sorted: 1,
        finishedAt: "2026-12-11T00:00:00Z",
        cancelled: false,
      });
    });
    expect(useAppStore.getState().profileProbePatchSequences["p-1"]).toBe(1);
    await waitFor(() =>
      expect(
        mockedInvoke.mock.calls.filter(([command]) => command === "profile_list"),
      ).toHaveLength(1),
    );
    await waitFor(() => expect(useAppStore.getState().profiles[0]?.serviceResults).toEqual([freshResult]));
    const row = useAppStore.getState().profiles[0];
    expect(row?.latencyMs).toBe(21);
    expect(row?.reachable).toBe(true);
    expect(row?.checkedAt).toBe("2026-12-11T00:00:00Z");
  });

  it("refreshes only the current-scope row and leaves other profiles unchanged", async () => {
    const other: Profile = {
      ...server,
      id: "p-2",
      serverId: "p-2",
      checkedAt: "2026-12-10T00:00:00Z",
    };
    const p1Fresh: Profile = {
      ...server,
      latencyMs: 99,
      reachable: false,
      checkedAt: "2026-12-11T00:00:00Z",
      serviceResults: [{
        serviceProfileId: "svc-1",
        name: "Fresh",
        reachable: true,
        latencyMs: 18,
        failureCode: null,
        message: null,
        checkedAt: "2026-12-11T00:00:00Z",
      }],
    };
    const p2Fresh: Profile = { ...other, checkedAt: "2026-12-11T00:00:00Z" };
    mockedInvoke.mockImplementation(async (command) => {
      if (command === "profile_list") return [p1Fresh, p2Fresh] as never;
      return undefined as never;
    });
    act(() => {
      useAppStore.setState({ profiles: [server, other] });
      useAppStore.getState().setProbeServer({
        profileId: "p-1",
        status: "done",
        latencyMs: 21,
        serviceResults: [eventServiceResult],
        scope: "current",
      });
    });
    await waitFor(() =>
      expect(
        mockedInvoke.mock.calls.filter(([command]) => command === "profile_list"),
      ).toHaveLength(1),
    );
    await waitFor(() => expect(useAppStore.getState().profiles[0]?.serviceResults).toEqual(p1Fresh.serviceResults));
    expect(useAppStore.getState().profiles[1]).toEqual(other);
  });

  it("cancelled mass finish merges only persisted rows", async () => {
    const unprobed: Profile = {
      ...server,
      id: "p-2",
      serverId: "p-2",
      checkedAt: "2026-12-10T00:00:00Z",
    };
    const persisted: Profile = {
      ...server,
      latencyMs: 99,
      reachable: false,
      checkedAt: "2026-12-11T00:00:00Z",
      serviceResults: [{
        serviceProfileId: "svc-1",
        name: "Fresh",
        reachable: true,
        latencyMs: 18,
        failureCode: null,
        message: null,
        checkedAt: "2026-12-11T00:00:00Z",
      }],
    };
    mockedInvoke.mockImplementation(async (command) => {
      if (command === "profile_list") return [persisted] as never;
      return undefined as never;
    });
    act(() => {
      useAppStore.setState({ profiles: [server, unprobed] });
      useAppStore.getState().setProbeServer({
        profileId: "p-1",
        status: "done",
        latencyMs: 21,
        serviceResults: [eventServiceResult],
      });
      useAppStore.getState().setProbeFinished({
        tested: 1,
        sorted: 0,
        finishedAt: "2026-12-11T00:00:00Z",
        cancelled: true,
      });
    });
    await waitFor(() =>
      expect(
        mockedInvoke.mock.calls.filter(([command]) => command === "profile_list"),
      ).toHaveLength(1),
    );
    await waitFor(() => expect(useAppStore.getState().profiles[0]?.serviceResults).toEqual(persisted.serviceResults));
    const state = useAppStore.getState();
    expect(state.profiles[0]?.latencyMs).toBe(21);
    expect(state.profiles[0]?.reachable).toBe(true);
    expect(state.profiles[1]).toEqual(unprobed);
  });

  it("ignores a stale profile_list response after a newer probe patch", async () => {
    const oldResult = {
      ...eventServiceResult,
      name: "Old",
      latencyMs: 10,
      checkedAt: "2026-12-10T00:00:00Z",
    };
    const newResult = {
      ...eventServiceResult,
      name: "New",
      latencyMs: 21,
      checkedAt: "2026-12-11T00:00:00Z",
    };
    const stale: Profile = {
      ...server,
      latencyMs: 5,
      checkedAt: "2026-12-10T00:00:00Z",
      serviceResults: [oldResult],
    };
    let resolveList!: (rows: Profile[]) => void;
    const pendingList = new Promise<Profile[]>((resolve) => {
      resolveList = resolve;
    });
    const neverResolves = new Promise<Profile[]>(() => {});
    let listCalls = 0;
    mockedInvoke.mockImplementation(async (command) => {
      if (command === "profile_list") {
        listCalls += 1;
        return (listCalls === 1 ? pendingList : neverResolves) as never;
      }
      return undefined as never;
    });
    act(() => {
      useAppStore.setState({ profiles: [stale] });
      useAppStore.getState().setProbeServer({
        profileId: "p-1",
        status: "done",
        latencyMs: 11,
        serviceResults: [eventServiceResult],
        scope: "current",
      });
    });
    expect(
      mockedInvoke.mock.calls.filter(([command]) => command === "profile_list"),
    ).toHaveLength(1);
    act(() => {
      useAppStore.getState().setProbeServer({
        profileId: "p-1",
        status: "done",
        latencyMs: 21,
        serviceResults: [eventServiceResult],
        scope: "current",
      });
    });
    expect(useAppStore.getState().profileProbePatchSequences["p-1"]).toBe(2);
    await act(async () => {
      resolveList([{
        ...stale,
        latencyMs: 99,
        reachable: false,
        checkedAt: "2026-12-11T00:00:00Z",
        serviceResults: [newResult],
      }]);
      await pendingList;
    });
    const row = useAppStore.getState().profiles[0];
    expect(row?.latencyMs).toBe(21);
    expect(row?.reachable).toBe(true);
    expect(row?.checkedAt).toBe("2026-12-10T00:00:00Z");
    expect(row?.serviceResults).toEqual([oldResult]);
  });

  it("syncs selected profile with authoritative connected connection-state", () => {
    render(<App />);
    const handlers = mockedListen.mock.calls
      .filter(([name]) => name === "connection-state")
      .map(([, handler]) => handler);
    expect(handlers.length).toBeGreaterThan(0);

    act(() => {
      handlers.forEach((handler) =>
        handler?.({
          payload: { status: "connected", profileId: "p-2", proxyPort: 10808 },
        } as never),
      );
    });

    expect(useAppStore.getState().selectedProfileId).toBe("p-2");
  });

  it("does not mark a server reachable when enabled service results are missing", () => {
    act(() => {
      useAppStore.getState().setProfiles([
        {
          id: "p-1",
          subscriptionId: "sub-1",
          serverId: "s-1",
          link: "vmess://x",
          remarks: "node",
          protocol: "vmess",
          address: "127.0.0.1",
          port: 443,
          rawConfig: "{}",
          present: true,
          reachable: true,
          latencyMs: 12,
          checkedAt: null,
          sortIndex: 0,
          createdAt: "2026-01-01T00:00:00.000Z",
          updatedAt: "2026-01-01T00:00:00.000Z",
          tags: [],
          blacklisted: false,
        },
      ]);
      useAppStore.getState().setServiceProfiles([
        {
          id: "svc-1",
          name: "Google",
          testUrls: [{
            url: "https://www.google.com",
            deepProbe: true,
            customBytes: false,
            customSuccessCodes: false,
          }],
          isEnabled: true,
          isDefault: true,
          createdAt: "2026-01-01T00:00:00.000Z",
          updatedAt: "2026-01-01T00:00:00.000Z",
        },
      ]);
      useAppStore.getState().setProbeServer({
        profileId: "p-1",
        status: "done",
        latencyMs: 25,
        serviceResults: [],
      });
    });
    expect(useAppStore.getState().profiles[0]?.reachable).toBe(false);
  });
    
  it("shows not tested yet on every row pending in the current run, even previously ok", async () => {
    const okServer: Profile = {
      ...server,
      id: "p-ok",
      serverId: "p-ok",
      latencyMs: 20,
      reachable: true,
      checkedAt: "2026-12-08T00:00:00Z",
    };
    act(() => {
      useAppStore.setState({
        profiles: [server, importedServer, okServer],
      });
      useAppStore.getState().setProbeStarted(["p-1", "p-2", "p-ok"]);
      useAppStore.getState().setProbeServer({
        profileId: "p-1",
        status: "testing",
        latencyMs: null,
        serviceResults: [],
      });
    });
    render(<Servers />);

    const row = (id: string) =>
      screen
        .getAllByTestId("server-row")
        .find((element) => element.getAttribute("data-profile-id") === id);
    expect(row("p-1")?.textContent).toContain("Testing...");
    expect(row("p-1")?.textContent).not.toContain("not tested yet");
    expect(row("p-2")?.textContent).toContain("not tested yet");
    // Prior `ok` + `checkedAt` no longer keeps a stale label during the run.
    expect(row("p-ok")?.textContent).toContain("not tested yet");
    expect(row("p-ok")?.textContent).not.toContain("ok");
    expect(useAppStore.getState().probeResultIds).toEqual([]);

    act(() => {
      useAppStore.getState().setProbeServer({
        profileId: "p-ok",
        status: "done",
        latencyMs: 33,
        serviceResults: [],
      });
    });
    expect(useAppStore.getState().probeResultIds).toEqual(["p-ok"]);
    expect(row("p-ok")?.textContent).not.toContain("not tested yet");
    expect(row("p-ok")?.textContent).toContain("ok");

    act(() => {
      useAppStore.getState().setProbeServer({
        profileId: "p-2",
        status: "failed",
        latencyMs: null,
        serviceResults: [],
      });
    });
    expect(useAppStore.getState().probeResultIds).toEqual(["p-ok", "p-2"]);
    expect(row("p-2")?.textContent).not.toContain("not tested yet");
    expect(row("p-2")?.textContent).toContain("failed");

    act(() => {
      useAppStore.getState().setProbeFinished({
        tested: 3,
        sorted: 0,
        finishedAt: "2026-12-09T00:00:00Z",
        cancelled: false,
      });
    });
    expect(useAppStore.getState().probeResultIds).toEqual([]);
    for (const id of ["p-1", "p-2", "p-ok"]) {
      expect(row(id)?.textContent).not.toContain("not tested yet");
    }
    expect(row("p-ok")?.textContent).toContain("ok");
  });

  it("shows per-server testing and disables Run test", async () => {
    act(() => {
      useAppStore.getState().setProbeServer({
        profileId: "p-1",
        status: "testing",
        latencyMs: null,
        serviceResults: [],
      });
    });
    render(<Servers />);

    expect(screen.getByTestId("server-row").textContent).toContain("Testing...");
    expect(
      (screen.getByRole("button", { name: "Testing..." }) as HTMLButtonElement).disabled,
    ).toBe(true);
    expect(
      (screen.getByRole("button", { name: "Stop test" }) as HTMLButtonElement).disabled,
    ).toBe(false);

    fireEvent.click(screen.getByRole("button", { name: "Stop test" }));
    await waitFor(() =>
      expect(mockedInvoke).toHaveBeenCalledWith("probe_cancel",),
    );
    expect(
      (screen.getByRole("button", { name: "Stopping…" }) as HTMLButtonElement).disabled,
    ).toBe(true);
  });

  it("current-scope probe events patch only their row and leave mass run state alone", async () => {
    const okServer: Profile = {
      ...server,
      id: "p-ok",
      serverId: "p-ok",
      latencyMs: 20,
      reachable: true,
      checkedAt: "2026-12-08T00:00:00Z",
    };
    act(() => {
      useAppStore.setState({ profiles: [server, okServer] });
      useAppStore.getState().setProbeStarted(["p-1"]);
      useAppStore.getState().setProbeServer({
        profileId: "p-1",
        status: "testing",
        latencyMs: null,
        serviceResults: [],
      });
      useAppStore.getState().setProbeServer({
        profileId: "p-ok",
        status: "testing",
        latencyMs: null,
        serviceResults: [],
        scope: "current",
      } as never);
    });
    expect(useAppStore.getState().probeTestingIds).toEqual(["p-1"]);

    act(() => {
      useAppStore.getState().setProbeServer({
        profileId: "p-ok",
        status: "done",
        latencyMs: 42,
        serviceResults: [],
        scope: "current",
      } as never);
    });
    const state = useAppStore.getState();
    expect(state.probeResultIds).toEqual([]);
    expect(state.probeTesting).toBe(true);
    expect(state.profiles.find((p) => p.id === "p-ok")?.latencyMs).toBe(42);
  });

  it("current-scope cancelled events keep the stored row result", () => {
    const okServer: Profile = {
      ...server,
      id: "p-ok",
      serverId: "p-ok",
      latencyMs: 20,
      reachable: true,
      checkedAt: "2026-12-08T00:00:00Z",
    };
    act(() => {
      useAppStore.setState({ profiles: [okServer] });
      useAppStore.getState().setProbeServer({
        profileId: "p-ok",
        status: "cancelled",
        latencyMs: null,
        serviceResults: [],
        scope: "current",
      } as never);
    });
    const row = useAppStore.getState().profiles[0];
    expect(row?.latencyMs).toBe(20);
    expect(row?.reachable).toBe(true);
  });

  it("tracks live server statuses and progress counts from probe events", () => {
    render(<App />);

    act(() => {
      eventHandler("probe-server")?.({
        payload: {
          profileId: "p-1",
          status: "testing",
          latencyMs: null,
          serviceResults: [],
        },
      } as never);
    });
    act(() => {
      eventHandler("probe-progress")?.({ payload: { tested: 1, total: 2 } } as never);
    });

    expect(useAppStore.getState().probeTesting).toBe(true);
    expect(useAppStore.getState().probeTestingIds).toEqual(["p-1"]);
    expect(useAppStore.getState().probeTested).toBe(1);
    expect(useAppStore.getState().probeTotal).toBe(2);

    act(() => {
      eventHandler("probe-server")?.({
        payload: {
          profileId: "p-1",
          status: "done",
          latencyMs: 12,
          serviceResults: [],
        },
      } as never);
    });
    expect(useAppStore.getState().probeTesting).toBe(true);
    expect(useAppStore.getState().probeTestingIds).toEqual([]);
    expect(useAppStore.getState().profiles[0]?.latencyMs).toBe(12);
    expect(useAppStore.getState().profiles[0]?.reachable).toBe(true);

    act(() => {
      eventHandler("probe-server")?.({
        payload: {
          profileId: "p-1",
          status: "testing",
          latencyMs: null,
          serviceResults: [],
        },
      } as never);
    });
    act(() => {
      eventHandler("probe-server")?.({
        payload: {
          profileId: "p-1",
          status: "cancelled",
          latencyMs: null,
          serviceResults: [],
        },
      } as never);
    });
    expect(useAppStore.getState().probeTesting).toBe(true);
    expect(useAppStore.getState().probeTestingIds).toEqual([]);
  });

  it("tracks current-run result ids and clears them when the run restarts", () => {
    render(<App />);

    act(() => {
      eventHandler("probe-server")?.({
        payload: {
          profileId: "p-1",
          status: "testing",
          latencyMs: null,
          serviceResults: [],
        },
      } as never);
    });
    expect(useAppStore.getState().probeResultIds).toEqual([]);

    act(() => {
      eventHandler("probe-server")?.({
        payload: {
          profileId: "p-1",
          status: "done",
          latencyMs: 12,
          serviceResults: [],
        },
      } as never);
    });
    expect(useAppStore.getState().probeResultIds).toEqual(["p-1"]);

    // A cancelled stop carries no sample and must not mark the row settled.
    act(() => {
      eventHandler("probe-server")?.({
        payload: {
          profileId: "p-1",
          status: "cancelled",
          latencyMs: null,
          serviceResults: [],
        },
      } as never);
    });
    expect(useAppStore.getState().probeResultIds).toEqual(["p-1"]);

    // `setProbeStarted` opens a new run: stale results are dropped.
    act(() => {
      useAppStore.getState().setProbeStarted(["p-1"]);
    });
    expect(useAppStore.getState().probeResultIds).toEqual([]);

    act(() => {
      eventHandler("probe-server")?.({
        payload: {
          profileId: "p-1",
          status: "done",
          latencyMs: 12,
          serviceResults: [],
        },
      } as never);
    });
    expect(useAppStore.getState().probeResultIds).toEqual(["p-1"]);

    act(() => {
      useAppStore.getState().setProbeSettled();
    });
    expect(useAppStore.getState().probeResultIds).toEqual([]);
  });

  it("starts a fresh result set when a new cycle begins with no highlights left", () => {
    render(<App />);

    act(() => {
      useAppStore.setState({ probeTesting: true, probeTestingIds: [], probeResultIds: ["p-1"] });
    });
    act(() => {
      eventHandler("probe-server")?.({
        payload: {
          profileId: "p-2",
          status: "testing",
          latencyMs: null,
          serviceResults: [],
        },
      } as never);
    });

    expect(useAppStore.getState().probeTestingIds).toEqual(["p-2"]);
    expect(useAppStore.getState().probeResultIds).toEqual([]);
  });

  it("keeps the run active between servers when no row is highlighted", () => {
    act(() => {
      useAppStore.setState({ probeTesting: true, probeTestingIds: ["p-1"] });
    });
    render(<App />);

    act(() => {
      eventHandler("probe-server")?.({
        payload: {
          profileId: "p-1",
          status: "done",
          latencyMs: 12,
          serviceResults: [],
        },
      } as never);
    });

    expect(useAppStore.getState().probeTesting).toBe(true);
    expect(useAppStore.getState().probeTestingIds).toEqual([]);
  });

  it("patches done and failed rows before probe_run settles", () => {
    render(<App />);

    act(() => {
      eventHandler("probe-server")?.({
        payload: {
          profileId: "p-1",
          status: "testing",
          latencyMs: null,
          serviceResults: [],
        },
      } as never);
    });
    act(() => {
      eventHandler("probe-server")?.({
        payload: {
          profileId: "p-1",
          status: "done",
          latencyMs: 34,
          serviceResults: [{ serviceProfileId: "default-google", reachable: true }],
        },
      } as never);
    });
    expect(useAppStore.getState().profiles[0]?.latencyMs).toBe(34);
    expect(useAppStore.getState().profiles[0]?.reachable).toBe(true);
    expect(useAppStore.getState().probeTestingIds).toEqual([]);

    act(() => {
      eventHandler("probe-server")?.({
        payload: {
          profileId: "p-1",
          status: "failed",
          latencyMs: null,
          serviceResults: [],
        },
      } as never);
    });
    expect(useAppStore.getState().profiles[0]?.latencyMs).toBe(null);
    expect(useAppStore.getState().profiles[0]?.reachable).toBe(false);
  });

  it("cancelled removes highlight without overwriting the row", () => {
    render(<App />);

    act(() => {
      eventHandler("probe-server")?.({
        payload: {
          profileId: "p-1",
          status: "done",
          latencyMs: 30,
          serviceResults: [{ serviceProfileId: "default-google", reachable: true }],
        },
      } as never);
    });
    expect(useAppStore.getState().profiles[0]?.latencyMs).toBe(30);
    expect(useAppStore.getState().profiles[0]?.reachable).toBe(true);

    act(() => {
      eventHandler("probe-server")?.({
        payload: {
          profileId: "p-1",
          status: "testing",
          latencyMs: null,
          serviceResults: [],
        },
      } as never);
    });
    expect(useAppStore.getState().probeTestingIds).toEqual(["p-1"]);

    act(() => {
      eventHandler("probe-server")?.({
        payload: {
          profileId: "p-1",
          status: "cancelled",
          latencyMs: null,
          serviceResults: [],
        },
      } as never);
    });
    expect(useAppStore.getState().probeTestingIds).toEqual([]);
    expect(useAppStore.getState().profiles[0]?.latencyMs).toBe(30);
    expect(useAppStore.getState().profiles[0]?.reachable).toBe(true);
  });

  it("reports cancellation and clears testing state on probe-finished", async () => {
    act(() => {
      useAppStore.setState({
        probeTesting: true,
        probeTestingIds: ["p-1"],
        probeCancelled: false,
        notice: null,
      });
    });
    render(<App />);

    act(() => {
      eventHandler("probe-cancelled")?.({ payload: {} } as never);
    });
    expect(useAppStore.getState().probeCancelled).toBe(true);

    act(() => {
      eventHandler("probe-finished")?.({
        payload: {
          tested: 3,
          sorted: 0,
          finishedAt: "2026-11-25T00:00:00Z",
          cancelled: true,
        },
      } as never);
    });

    const state = useAppStore.getState();
    expect(state.probeTesting).toBe(false);
    expect(state.probeTestingIds).toEqual([]);
    expect(state.probeResultIds).toEqual([]);
    expect(state.probeCancelled).toBe(true);
    await waitFor(() =>
      expect(screen.getByRole("region", { name: /Notifications/ }).textContent).toContain(
        "Test cancelled",
      ),
    );
  });

  it("a new backend test run clears a stale probeCancelled", () => {
    act(() => {
      useAppStore.setState({
        probeCancelled: true,
        probeTesting: false,
        probeTestingIds: [],
      });
    });
    render(<App />);

    act(() => {
      eventHandler("probe-server")?.({
        payload: {
          profileId: "p-1",
          status: "testing",
          latencyMs: null,
          serviceResults: [],
        },
      } as never);
    });

    expect(useAppStore.getState().probeCancelled).toBe(false);
    expect(useAppStore.getState().probeTesting).toBe(true);
  });

  it("stores update state through its setters", () => {
    const info: UpdateInfo = {
      version: "0.2.0",
      currentVersion: "0.1.0",
      notes: null,
      pubDate: null,
      canInstallInApp: true,
      releaseUrl: "https://example.com/releases/v0.2.0",
    };

    act(() => {
      useAppStore.getState().setUpdate(info);
      useAppStore.getState().setUpdateInstalling(true);
      useAppStore.getState().setUpdateProgress({ phase: "downloading", received: 5, total: 10 });
    });

    const state = useAppStore.getState();
    expect(state.update).toEqual(info);
    expect(state.updateInstalling).toBe(true);
    expect(state.updateProgress).toEqual({ phase: "downloading", received: 5, total: 10 });

    act(() => {
      useAppStore.getState().setUpdate(null);
      useAppStore.getState().setUpdateInstalling(false);
      useAppStore.getState().setUpdateProgress(null);
    });
    const cleared = useAppStore.getState();
    expect(cleared.update).toBeNull();
    expect(cleared.updateInstalling).toBe(false);
    expect(cleared.updateProgress).toBeNull();
  });

  it("parses and stores update-progress events, ignoring invalid payloads", () => {
    render(<App />);

    act(() => {
      eventHandler("update-progress")?.({
        payload: { phase: "downloading", received: 4, total: 8 },
      } as never);
    });
    expect(useAppStore.getState().updateProgress).toEqual({
      phase: "downloading",
      received: 4,
      total: 8,
    });

    act(() => {
      eventHandler("update-progress")?.({ payload: { phase: "unknown" } } as never);
    });
    expect(useAppStore.getState().updateProgress).toEqual({
      phase: "downloading",
      received: 4,
      total: 8,
    });
  });
});
