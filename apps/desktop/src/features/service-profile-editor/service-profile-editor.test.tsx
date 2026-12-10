import "../../test-setup";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import type { ServiceProfile } from "@mglaroute/contracts";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

vi.mock("../../lib/invoke", () => ({ invoke: vi.fn() }));

import { invoke } from "../../lib/invoke";
import { useAppStore } from "../../stores/app.store";
import { ServiceProfileEditor } from "./ServiceProfileEditor";

const mockedInvoke = vi.mocked(invoke);

const profile: ServiceProfile = {
  id: "svc-1",
  name: "Critical services",
  testUrls: [{ url: "https://svc.example/health", deepProbe: true, customBytes: false, customSuccessCodes: false }],
  isEnabled: true,
  isDefault: false,
  createdAt: "2026-11-24T00:00:00Z",
  updatedAt: "2026-11-24T00:00:00Z",
};

describe("ServiceProfileEditor card list", () => {
  afterEach(() => {
    cleanup();
  });

  beforeEach(() => {
    vi.clearAllMocks();
    useAppStore.setState({ serviceProfiles: [], notice: null });
    mockedInvoke.mockResolvedValue([] as never);
  });

  it("loads service profiles on mount", async () => {
    render(<ServiceProfileEditor />);
    await waitFor(() => expect(mockedInvoke).toHaveBeenCalledWith("service_profile_list"));
  });

  it("removes a card and refreshes the list", async () => {
    useAppStore.setState({ serviceProfiles: [profile] });
    render(<ServiceProfileEditor />);
    expect(screen.getByText("Critical services")).not.toBeNull();
    fireEvent.click(screen.getByRole("button", { name: "Delete" }));
    await waitFor(() =>
      expect(mockedInvoke).toHaveBeenCalledWith("service_profile_remove", { id: "svc-1" }),
    );
    await waitFor(() =>
      expect(mockedInvoke.mock.calls.filter(([command]) => command === "service_profile_list").length)
        .toBeGreaterThanOrEqual(2),
    );
  });

  it("shows a generic notice when loading fails", async () => {
    mockedInvoke.mockImplementation(async (command) => {
      if (command === "service_profile_list") throw new Error("sqlite os error");
      return [] as never;
    });
    render(<ServiceProfileEditor />);
    await waitFor(() =>
      expect(useAppStore.getState().notice).toBe("Could not load service profiles"),
    );
    expect(screen.queryByText(/native|sqlite|os error/i)).toBeNull();
  });
});
