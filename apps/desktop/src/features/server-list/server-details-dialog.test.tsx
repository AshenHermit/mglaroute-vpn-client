import { act, cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import type { Profile, ServiceProfile } from "@mglaroute/contracts";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { useAppStore } from "../../stores/app.store";
import { ServerDetailsDialog } from "./ServerDetailsDialog";

const profile: Profile = {
  id: "p-1",
  subscriptionId: "sub-1",
  serverId: "p-1",
  link: "vless://example",
  remarks: "node 1",
  protocol: "vless",
  address: "node.example.com",
  port: 443,
  rawConfig: "{}",
  present: true,
  latencyMs: 42,
  reachable: true,
  checkedAt: null,
  sortIndex: 0,
  createdAt: "2026-11-24T00:00:00Z",
  updatedAt: "2026-11-24T00:00:00Z",
  tags: [],
  blacklisted: false,
};

const serviceProfile: ServiceProfile = {
  id: "svc-1",
  name: "Default service",
  testUrls: [{
    url: "https://example.com/generate_204",
    deepProbe: true,
    customBytes: false,
    customSuccessCodes: false,
  }],
  isEnabled: true,
  isDefault: true,
  createdAt: "2026-11-24T00:00:00Z",
  updatedAt: "2026-11-24T00:00:00Z",
};

function renderDialog(
  overrides: Partial<React.ComponentProps<typeof ServerDetailsDialog>> = {},
) {
  const props = {
    profileId: "p-1",
    connected: false,
    favorite: false,
    onClose: vi.fn(),
    onSetActive: vi.fn(),
    onToggleFavorite: vi.fn(),
    ...overrides,
  };
  return { ...render(<ServerDetailsDialog {...props} />), props };
}

describe("ServerDetailsDialog", () => {
  beforeEach(() => {
    useAppStore.setState({
      profiles: [profile],
      serviceProfiles: [serviceProfile],
    });
  });

  afterEach(cleanup);

  it("renders server facts without revealing link or raw config", () => {
    renderDialog();
    const dialog = within(screen.getByRole("dialog"));
    expect(dialog.getByText("node 1")).toBeTruthy();
    expect(dialog.getByText("vless")).toBeTruthy();
    expect(dialog.getByText("node.example.com")).toBeTruthy();
    expect(dialog.getByText("443")).toBeTruthy();
    expect(dialog.getByText("42 ms")).toBeTruthy();
    expect(dialog.queryByText("vless://example")).toBeNull();
    expect(dialog.queryByText("{}")).toBeNull();
  });

  it("sets the shown server active", () => {
    const { props } = renderDialog();
    fireEvent.click(screen.getByRole("button", { name: "Set active" }));
    expect(props.onSetActive).toHaveBeenCalledWith("p-1");
  });

  it("shows a Connected badge only for the connected server", () => {
    const { rerender } = renderDialog();
    expect(screen.queryByText("Connected")).toBeNull();

    rerender(<ServerDetailsDialog profileId="p-1" connected favorite={false} onClose={vi.fn()} onSetActive={vi.fn()} onToggleFavorite={vi.fn()} />);
    expect(screen.getByText("Connected")).toBeTruthy();
  });

  it("toggles favorite from the details dialog", () => {
    const { props, rerender } = renderDialog();
    const button = screen.getByRole("button", { name: "Favorite" });
    expect(button.getAttribute("aria-pressed")).toBe("false");
    fireEvent.click(button);
    expect(props.onToggleFavorite).toHaveBeenCalledTimes(1);

    rerender(<ServerDetailsDialog profileId="p-1" connected={false} favorite onClose={vi.fn()} onSetActive={vi.fn()} onToggleFavorite={vi.fn()} />);
    const pressed = screen.getByRole("button", { name: "Remove favorite" });
    expect(pressed.getAttribute("aria-pressed")).toBe("true");
  });

  it("closes from the close button", () => {
    const { props } = renderDialog();
    fireEvent.click(screen.getByRole("button", { name: "Close dialog" }));
    expect(props.onClose).toHaveBeenCalled();
  });

  it("renders nothing without a matching profile id", () => {
    renderDialog({ profileId: null });
    expect(screen.queryByRole("dialog")).toBeNull();
  });

  it("shows per-service probe details with safe failure reasons", () => {
    const detailed: Profile = {
      ...profile,
      reachable: false,
      latencyMs: 88,
      checkedAt: "2026-12-09T12:00:00Z",
      serviceResults: [
        {
          serviceProfileId: "svc-ok",
          name: "Passing service",
          reachable: true,
          latencyMs: 12,
          failureCode: null,
          message: null,
          checkedAt: "2026-12-09T12:00:00Z",
        },
        {
          serviceProfileId: "svc-failed",
          name: "Failing service",
          reachable: false,
          latencyMs: 123,
          failureCode: "body_too_short",
          message: "Response body was too short",
          checkedAt: "2026-12-09T12:00:00Z",
        },
      ],
    };
    act(() => {
      useAppStore.setState({ profiles: [detailed] });
    });
    renderDialog();
    const dialog = within(screen.getByRole("dialog"));
    expect(dialog.getByText("Passing service")).toBeTruthy();
    expect(dialog.getByText("Failing service")).toBeTruthy();
    expect(dialog.getByText("12 ms")).toBeTruthy();
    expect(dialog.getByText("123 ms")).toBeTruthy();
    expect(dialog.getByText("body_too_short")).toBeTruthy();
    expect(dialog.getByText("Response body was too short")).toBeTruthy();
    expect(dialog.getByText("Service results are from the last completed test")).toBeTruthy();
  });

  it("updates an open dialog from live profile state", () => {
    renderDialog();
    const dialogElement = screen.getByRole("dialog");
    const dialog = within(dialogElement);
    expect(dialog.getByText("42 ms")).toBeTruthy();
    expect(dialog.getByText("not tested yet")).toBeTruthy();

    act(() => {
      useAppStore.setState({
        profiles: [{
          ...profile,
          latencyMs: 21,
          reachable: true,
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
        }],
      });
    });

    expect(screen.getByRole("dialog")).toBe(dialogElement);
    const updated = within(dialogElement);
    expect(updated.getByText("21 ms")).toBeTruthy();
    expect(updated.getByText("Fresh")).toBeTruthy();
    expect(updated.getByText("18 ms")).toBeTruthy();
    expect(updated.getAllByText("ok")).toHaveLength(2);
  });

  it("uses checkedAt for overall state when no service profiles are enabled", () => {
    act(() => {
      useAppStore.setState({
        profiles: [{ ...profile, reachable: true, checkedAt: "2026-12-11T00:00:00Z" }],
        serviceProfiles: [],
      });
    });
    renderDialog();
    const dialog = within(screen.getByRole("dialog"));
    expect(dialog.getByText("ok")).toBeTruthy();
    expect(dialog.getByText(new Date("2026-12-11T00:00:00Z").toLocaleString())).toBeTruthy();
    expect(dialog.getByText("No enabled service profiles")).toBeTruthy();
  });

  it("shows not tested and no services when no checkedAt is persisted", () => {
    act(() => {
      useAppStore.setState({
        profiles: [{ ...profile, checkedAt: null }],
        serviceProfiles: [],
      });
    });
    renderDialog();
    const dialog = within(screen.getByRole("dialog"));
    expect(dialog.getByText("not tested yet")).toBeTruthy();
    expect(dialog.getByText("No enabled service profiles")).toBeTruthy();
  });

  it("omits invented service details for legacy profiles", () => {
    act(() => {
      useAppStore.setState({
        profiles: [{
          ...profile,
          checkedAt: null,
          serviceResults: [{
            serviceProfileId: "svc-1",
            name: "Default service",
            reachable: false,
            latencyMs: null,
            failureCode: "not_tested",
            message: null,
            checkedAt: null,
          }],
        }],
        serviceProfiles: [serviceProfile],
      });
    });
    renderDialog();
    const dialog = within(screen.getByRole("dialog"));
    expect(dialog.getByText("Availability")).toBeTruthy();
    expect(dialog.getAllByText("not tested yet")).toHaveLength(1);
    expect(dialog.getByText("No saved result for this service")).toBeTruthy();
    expect(dialog.queryByText("Passing service")).toBeNull();
    expect(dialog.queryByText("body_too_short")).toBeNull();
  });
});
