import { cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import type { Profile } from "@mglaroute/contracts";
import { afterEach, describe, expect, it, vi } from "vitest";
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
};

describe("ServerDetailsDialog", () => {
  afterEach(cleanup);

  it("renders server facts without revealing link or raw config", () => {
    render(
      <ServerDetailsDialog
        profile={profile}
        connected={false}
        favorite={false}
        onClose={vi.fn()}
        onSetActive={vi.fn()}
        onToggleFavorite={vi.fn()}
      />,
    );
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
    const onSetActive = vi.fn();
    render(
      <ServerDetailsDialog
        profile={profile}
        connected={false}
        favorite={false}
        onClose={vi.fn()}
        onSetActive={onSetActive}
        onToggleFavorite={vi.fn()}
      />,
    );
    fireEvent.click(screen.getByRole("button", { name: "Set active" }));
    expect(onSetActive).toHaveBeenCalledWith("p-1");
  });

  it("shows a Connected badge only for the connected server", () => {
    const { rerender } = render(
      <ServerDetailsDialog
        profile={profile}
        connected={false}
        favorite={false}
        onClose={vi.fn()}
        onSetActive={vi.fn()}
        onToggleFavorite={vi.fn()}
      />,
    );
    expect(screen.queryByText("Connected")).toBeNull();

    rerender(
      <ServerDetailsDialog
        profile={profile}
        connected
        favorite={false}
        onClose={vi.fn()}
        onSetActive={vi.fn()}
        onToggleFavorite={vi.fn()}
      />,
    );
    expect(screen.getByText("Connected")).toBeTruthy();
  });

  it("toggles favorite from the details dialog", () => {
    const onToggleFavorite = vi.fn();
    const { rerender } = render(
      <ServerDetailsDialog
        profile={profile}
        connected={false}
        favorite={false}
        onClose={vi.fn()}
        onSetActive={vi.fn()}
        onToggleFavorite={onToggleFavorite}
      />,
    );
    const button = screen.getByRole("button", { name: "Favorite" });
    expect(button.getAttribute("aria-pressed")).toBe("false");
    fireEvent.click(button);
    expect(onToggleFavorite).toHaveBeenCalledTimes(1);

    rerender(
      <ServerDetailsDialog
        profile={profile}
        connected={false}
        favorite
        onClose={vi.fn()}
        onSetActive={vi.fn()}
        onToggleFavorite={onToggleFavorite}
      />,
    );
    const pressed = screen.getByRole("button", { name: "Remove favorite" });
    expect(pressed.getAttribute("aria-pressed")).toBe("true");
  });

  it("closes from the close button", () => {
    const onClose = vi.fn();
    render(
      <ServerDetailsDialog
        profile={profile}
        connected={false}
        favorite={false}
        onClose={onClose}
        onSetActive={vi.fn()}
        onToggleFavorite={vi.fn()}
      />,
    );
    fireEvent.click(screen.getByRole("button", { name: "Close dialog" }));
    expect(onClose).toHaveBeenCalled();
  });

  it("renders nothing without a profile", () => {
    render(
      <ServerDetailsDialog
        profile={null}
        connected={false}
        favorite={false}
        onClose={vi.fn()}
        onSetActive={vi.fn()}
        onToggleFavorite={vi.fn()}
      />,
    );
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
    render(
      <ServerDetailsDialog
        profile={detailed}
        connected={false}
        favorite={false}
        onClose={vi.fn()}
        onSetActive={vi.fn()}
        onToggleFavorite={vi.fn()}
      />,
    );
    const dialog = within(screen.getByRole("dialog"));
    expect(dialog.getByText("Availability")).toBeTruthy();
    expect(dialog.getByText("Passing service")).toBeTruthy();
    expect(dialog.getByText("Failing service")).toBeTruthy();
    expect(dialog.getByText("12 ms")).toBeTruthy();
    expect(dialog.getByText("123 ms")).toBeTruthy();
    expect(dialog.getByText("body_too_short")).toBeTruthy();
    expect(dialog.getByText("Response body was too short")).toBeTruthy();
    expect(dialog.getByText("Service results are from the last completed test")).toBeTruthy();
  });

  it("omits invented service details for legacy profiles", () => {
    render(
      <ServerDetailsDialog
        profile={{ ...profile, serviceResults: [] }}
        connected={false}
        favorite={false}
        onClose={vi.fn()}
        onSetActive={vi.fn()}
        onToggleFavorite={vi.fn()}
      />,
    );
    const dialog = within(screen.getByRole("dialog"));
    expect(dialog.getByText("Availability")).toBeTruthy();
    expect(dialog.getByText("not tested yet")).toBeTruthy();
    expect(dialog.queryByText("Passing service")).toBeNull();
    expect(dialog.queryByText("body_too_short")).toBeNull();
  });
});




