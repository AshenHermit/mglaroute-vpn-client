import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import type { Profile } from "@mglaroute/contracts";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { CommandInvocationError, invoke } from "../../lib/invoke";
import { useAppStore } from "../../stores/app.store";
import { ServerDetailsDialog } from "./ServerDetailsDialog";

vi.mock("../../lib/invoke", async (importOriginal) => {
  const actual = await importOriginal<typeof import("../../lib/invoke")>();
  return { ...actual, invoke: vi.fn() };
});

const mockedInvoke = vi.mocked(invoke);

const baseProfile: Profile = {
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
  tags: [],
  blacklisted: false,
  latencyMs: 42,
  reachable: true,
  checkedAt: null,
  sortIndex: 0,
  createdAt: "2026-11-24T00:00:00Z",
  updatedAt: "2026-11-24T00:00:00Z",
};

function renderDialog() {
  return render(
    <ServerDetailsDialog
      profileId="p-1"
      connected={false}
      favorite={false}
      onClose={vi.fn()}
      onSetActive={vi.fn()}
      onToggleFavorite={vi.fn()}
    />,
  );
}

describe("ServerDetailsDialog tags and blacklist", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    useAppStore.setState({
      profiles: [baseProfile],
      serviceProfiles: [],
      notice: null,
      noticeVariant: "info",
      noticeSeq: 0,
    });
    mockedInvoke.mockImplementation(async () => baseProfile as never);
  });

  afterEach(cleanup);

  it("shows current tags and blacklist state", () => {
    const profile = {
      ...baseProfile,
      tags: ["work", "vip"],
      blacklisted: true,
    };
    useAppStore.setState({ profiles: [profile] });
    renderDialog();

    const dialog = within(screen.getByRole("dialog"));
    expect(dialog.getByLabelText("Tag: work")).toBeTruthy();
    expect(dialog.getByLabelText("Tag: vip")).toBeTruthy();
    expect(dialog.getByRole("button", { name: "Unblacklist" })).toBeTruthy();
  });

  it("adds a tag through server_tag_add and refreshes the profile", async () => {
    const updated = { ...baseProfile, tags: ["work", "new"] };
    mockedInvoke.mockImplementation(async (command) => {
      if (command === "server_tag_add") return updated as never;
      if (command === "profile_list") return [updated] as never;
      return updated as never;
    });
    renderDialog();

    fireEvent.change(screen.getByPlaceholderText("Add tag"), {
      target: { value: "new" },
    });
    fireEvent.click(screen.getByRole("button", { name: "Add tag" }));

    await waitFor(() =>
      expect(mockedInvoke).toHaveBeenCalledWith("server_tag_add", {
        id: "p-1",
        tag: "new",
      }),
    );
    expect(await screen.findByLabelText("Tag: new")).toBeTruthy();
    expect(useAppStore.getState().profiles[0].tags).toEqual(["work", "new"]);
    expect(mockedInvoke).toHaveBeenCalledWith("profile_list");
  });

  it("removes a tag through server_tag_remove", async () => {
    const profile = { ...baseProfile, tags: ["work", "vip"] };
    const updated = { ...profile, tags: ["vip"] };
    useAppStore.setState({ profiles: [profile] });
    mockedInvoke.mockImplementation(async (command) => {
      if (command === "server_tag_remove") return updated as never;
      if (command === "profile_list") return [updated] as never;
      return updated as never;
    });
    renderDialog();

    fireEvent.click(screen.getByRole("button", { name: "Remove tag work" }));

    await waitFor(() =>
      expect(mockedInvoke).toHaveBeenCalledWith("server_tag_remove", {
        id: "p-1",
        tag: "work",
      }),
    );
    await waitFor(() =>
      expect(screen.queryByLabelText("Tag: work")).toBeNull(),
    );
  });

  it("reflects committed blacklist and shows a safe deferred-switch notice when connection is busy", async () => {
    const updated = { ...baseProfile, blacklisted: true };
    mockedInvoke.mockImplementation(async (command) => {
      if (command === "server_blacklist_set") {
        throw new CommandInvocationError(
          "server_blacklist_set",
          "connection_busy",
        );
      }
      if (command === "profile_list") return [updated] as never;
      return updated as never;
    });
    renderDialog();

    fireEvent.click(screen.getByRole("button", { name: "Blacklist" }));

    await waitFor(() =>
      expect(useAppStore.getState().notice).toBe(
        "Blacklisted; switch deferred while connection is busy",
      ),
    );
    expect(useAppStore.getState().profiles[0].blacklisted).toBe(true);
    expect(mockedInvoke).toHaveBeenCalledWith("profile_list");
    expect(screen.queryByText(/native|connection_busy|Secret/)).toBeNull();
  });
});
