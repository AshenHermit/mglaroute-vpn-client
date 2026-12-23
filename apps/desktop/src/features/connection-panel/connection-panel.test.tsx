import {
  act,
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { EVENTS, type Profile } from "@mglaroute/contracts";

vi.mock("../../lib/invoke", async (importOriginal) => {
  const actual = await importOriginal<typeof import("../../lib/invoke")>();
  return { ...actual, invoke: vi.fn() };
});
vi.mock("@tauri-apps/api/event", () => ({
  listen: vi.fn(() => Promise.resolve(() => {})),
}));

import { CommandInvocationError, invoke } from "../../lib/invoke";
import { listen } from "@tauri-apps/api/event";
import { useAppStore } from "../../stores/app.store";
import { disconnected, useConnectionStore } from "../../stores/connection.store";
import { ConnectionPanel } from "./ConnectionPanel";

const mockedInvoke = vi.mocked(invoke);
const mockedListen = vi.mocked(listen);

function makeProfile(id: string, remarks: string, address: string): Profile {
  return {
    id,
    subscriptionId: "sub-1",
    serverId: id,
    link: "vless://secret@node.example:443",
    remarks,
    protocol: "vless",
    address,
    port: 443,
    rawConfig: '{"secret":true}',
    present: true,
    latencyMs: 34,
    reachable: true,
    checkedAt: null,
    sortIndex: 0,
    createdAt: "2026-11-24T00:00:00Z",
    updatedAt: "2026-11-24T00:00:00Z",
    tags: [],
    blacklisted: false,
  };
}

describe("ConnectionPanel", () => {
  afterEach(() => {
    cleanup();
    vi.useRealTimers();
  });
  beforeEach(() => {
    vi.clearAllMocks();
    // clearAllMocks leaves queued `mockResolvedValueOnce` values behind; drop
    // them so one case cannot feed the next case's `connection_status` call.
    mockedInvoke.mockReset();
    useConnectionStore.getState().setState(disconnected);
    useAppStore.getState().setNotice(null);
    useAppStore.getState().setSelectedProfileId(null);
    useAppStore.getState().setProfiles([]);
    mockedInvoke.mockResolvedValue({
      status: "disconnected",
      profileId: null,
      proxyPort: null,
    });
  });

  it("connects with no selected profile and renders connection-state events", async () => {
    render(<ConnectionPanel />);

    await waitFor(() =>
      expect(mockedInvoke).toHaveBeenCalledWith(
        "connection_status",
      ),
    );

    fireEvent.click(within(screen.getByTestId("connection-details")).getByRole("button", { name: "Connect" }));
    await waitFor(() =>
      expect(mockedInvoke).toHaveBeenCalledWith(
        "connection_connect",
        { profileId: null },
      ),
    );

    const handler = mockedListen.mock.calls.find(
      ([event]) => event === EVENTS.connectionState,
    )?.[1];
    expect(handler).toBeTypeOf("function");
    act(() => {
      handler?.({
        payload: { status: "connected", profileId: "p-1", proxyPort: 10808 },
      } as never);
    });

    expect(screen.getByTestId("connection-status").textContent).toBe("Connected");
    expect(screen.getByText(/10808/)).toBeTruthy();
  });

  it("passes the selected profile id to connect", async () => {
    useAppStore.getState().setSelectedProfileId("p-2");
    render(<ConnectionPanel />);

    await waitFor(() =>
      expect(mockedInvoke).toHaveBeenCalledWith(
        "connection_status",
      ),
    );

    fireEvent.click(within(screen.getByTestId("connection-details")).getByRole("button", { name: "Connect" }));
    await waitFor(() =>
      expect(mockedInvoke).toHaveBeenCalledWith(
        "connection_connect",
        { profileId: "p-2" },
      ),
    );
  });

  it("keeps state intact when connect is rejected as connection_busy", async () => {
    const { queryByText, getByTestId } = render(<ConnectionPanel />);
    await waitFor(() =>
      expect(mockedInvoke).toHaveBeenCalledWith(
        "connection_status",
      ),
    );

    mockedInvoke.mockRejectedValueOnce(
      new CommandInvocationError("connection_connect", "connection_busy"),
    );
    fireEvent.click(within(screen.getByTestId("connection-details")).getByRole("button", { name: "Connect" }));

    await waitFor(() =>
      expect(useAppStore.getState().notice).toBe(
        "Connection operation in progress",
      ),
    );
    expect(queryByText("Connection faulted. Reconnect to continue.")).toBeNull();
    expect(getByTestId("connection-status").textContent).toBe("Disconnected");
  });

  it("shows a clear port-in-use notice without entering faulted state", async () => {
    const { queryByText, getByTestId } = render(<ConnectionPanel />);
    await waitFor(() =>
      expect(mockedInvoke).toHaveBeenCalledWith(
        "connection_status",
      ),
    );

    mockedInvoke.mockRejectedValueOnce(
      new CommandInvocationError("connection_connect", "port_in_use"),
    );
    fireEvent.click(within(screen.getByTestId("connection-details")).getByRole("button", { name: "Connect" }));

    await waitFor(() =>
      expect(useAppStore.getState().notice).toBe(
        "Proxy port is in use by another program. Change it in Settings or stop that program, then reconnect.",
      ),
    );
    expect(queryByText("Connection faulted. Reconnect to continue.")).toBeNull();
    expect(getByTestId("connection-status").textContent).toBe("Disconnected");
  });

  it("shows Reconnecting full+compact, yellow Disconnect button, no faulted alert; disconnect clears", async () => {
    act(() => {
      useAppStore.setState({
        profiles: [makeProfile("p-1", "node 1", "node.example.com")],
        selectedProfileId: "p-1",
      });
    });
    mockedInvoke.mockResolvedValueOnce({
      status: "reconnecting",
      profileId: "p-1",
      proxyPort: 10808,
    });
    render(<ConnectionPanel />);

    expect((await screen.findByTestId("connection-status")).textContent).toBe(
      "Reconnecting",
    );
    const compact = screen.getByTestId("connection-compact");
    expect(compact.textContent).toContain("Reconnecting");
    // compact status element keeps 420px boundary class
    expect(compact.innerHTML).toContain("@min-[420px]:inline");
    expect(screen.queryByRole("alert")).toBeNull();
    expect(
      screen.queryByText("Connection faulted. Reconnect to continue."),
    ).toBeNull();

    const power = within(screen.getByTestId("connection-details")).getByRole(
      "button",
      { name: "Disconnect" },
    );
    expect(power.className).toMatch(/amber|yellow/);
    expect(power.className).toMatch(/ring/);
    expect(power.className).toMatch(/border-amber|border-yellow/);

    mockedInvoke.mockResolvedValueOnce({
      status: "disconnected",
      profileId: null,
      proxyPort: null,
    });
    fireEvent.click(power);
    await waitFor(() =>
      expect(mockedInvoke).toHaveBeenCalledWith("connection_disconnect"),
    );
    await waitFor(() =>
      expect(screen.getByTestId("connection-status").textContent).toBe(
        "Disconnected",
      ),
    );
    expect(screen.getByTestId("connection-compact").textContent).not.toContain(
      "Reconnecting",
    );
  });

  it("keeps the faulted alert and the Reconnect name", async () => {
    mockedInvoke.mockResolvedValueOnce({
      status: "faulted",
      profileId: "p-1",
      proxyPort: 10808,
    });
    render(<ConnectionPanel />);

    expect((await screen.findByRole("alert")).textContent).toBe(
      "Connection faulted. Reconnect to continue.",
    );
    const power = within(screen.getByTestId("connection-details")).getByRole("button", { name: "Reconnect" });
    fireEvent.click(power);
    await waitFor(() =>
      expect(mockedInvoke).toHaveBeenCalledWith(
        "connection_connect",
        { profileId: null },
      ),
    );
  });

  it("shows the connected server while connected", async () => {
    act(() => {
      useAppStore.setState({
        profiles: [makeProfile("p-1", "node 1", "node.example.com")],
      });
    });
    mockedInvoke.mockResolvedValueOnce({
      status: "connected",
      profileId: "p-1",
      proxyPort: 10808,
    });
    render(<ConnectionPanel />);

    const active = await screen.findByTestId("active-server");
    expect(active.getAttribute("data-state")).toBe("connected");
    expect(active.textContent).toContain("node 1");
    expect(active.textContent).toContain("node.example.com");


  });

  it("shows the selected profile's remarks and address on active-server", async () => {
    act(() => {
      useAppStore.setState({
        profiles: [makeProfile("p-2", "Tokyo node", "203.0.113.7")],
        selectedProfileId: "p-2",
      });
    });
    render(<ConnectionPanel />);

    const active = await screen.findByTestId("active-server");
    expect(active.getAttribute("data-state")).toBe("active");
    expect(active.textContent).toContain("Tokyo node");
    expect(active.textContent).toContain("203.0.113.7");
    expect(active.textContent).not.toContain("vless://");
    expect(active.textContent).not.toContain("rawConfig");
  });

  it("shows the connected server id when it is missing from the profile list", async () => {
    render(<ConnectionPanel />);
    await waitFor(() =>
      expect(mockedInvoke).toHaveBeenCalledWith(
        "connection_status",
      ),
    );
    const handler = mockedListen.mock.calls.find(
      ([event]) => event === EVENTS.connectionState,
    )?.[1];
    expect(handler).toBeTypeOf("function");

    act(() => {
      handler?.({
        payload: { status: "connected", profileId: "p-gone", proxyPort: 10808 },
      } as never);
    });

    const active = screen.getByTestId("active-server");
    expect(active.getAttribute("data-state")).toBe("connected");
    expect(active.textContent).toContain("Connected server (not in list)");
    expect(active.textContent).toContain("p-gone");
    expect(active.textContent).not.toContain("No active server");
  });

  it("starts the timer at 00:00 on connect and resets after a disconnect event", async () => {
    render(<ConnectionPanel />);
    await waitFor(() =>
      expect(mockedInvoke).toHaveBeenCalledWith(
        "connection_status",
      ),
    );
    const handler = mockedListen.mock.calls.find(
      ([event]) => event === EVENTS.connectionState,
    )?.[1];
    expect(handler).toBeTypeOf("function");

    vi.useFakeTimers({ toFake: ["setInterval", "clearInterval"] });
    act(() => {
      handler?.({
        payload: { status: "connected", profileId: "p-1", proxyPort: 10808 },
      } as never);
    });

    expect(screen.getByTestId("connection-timer").textContent).toBe("00:00");
    act(() => {
      vi.advanceTimersByTime(2500);
    });
    expect(screen.getByTestId("connection-timer").textContent).toBe("00:02");

    act(() => {
      handler?.({
        payload: { status: "disconnected", profileId: null, proxyPort: null },
      } as never);
    });
    expect(screen.getByTestId("connection-timer").textContent).toBe("00:00");
    act(() => {
      vi.advanceTimersByTime(5000);
    });
    expect(screen.getByTestId("connection-timer").textContent).toBe("00:00");
  });

  it("expands connection facts via the chevron", async () => {
    act(() => {
      useAppStore.setState({
        profiles: [makeProfile("p-1", "node 1", "node.example.com")],
        selectedProfileId: "p-1",
      });
    });
    render(<ConnectionPanel />);

    const compact = await screen.findByTestId("connection-compact");
    expect(compact.textContent).toContain("node 1");
    const toggle = screen.getByRole("button", { name: "Details" });
    expect(toggle.getAttribute("aria-expanded")).toBe("false");

    fireEvent.click(toggle);
    expect(
      screen.getByRole("button", { name: "Hide details" }).getAttribute("aria-expanded"),
    ).toBe("true");
    expect(screen.getByText("Latency")).toBeTruthy();
    expect(screen.getAllByText("34 ms").length).toBeGreaterThan(0);
  });
});
