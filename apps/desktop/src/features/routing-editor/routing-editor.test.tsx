import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

vi.mock("../../lib/invoke", () => ({ invoke: vi.fn() }));

import { invoke } from "../../lib/invoke";
import { RoutingEditor } from "./RoutingEditor";

const mockedInvoke = vi.mocked(invoke);
const timestamp = "2026-11-27T00:00:00Z";

const profiles = [
  {
    id: "rp-1",
    name: "Bypass local",
    isActive: true,
    sort: 0,
    createdAt: timestamp,
    updatedAt: timestamp,
  },
  {
    id: "rp-2",
    name: "Proxy all",
    isActive: false,
    sort: 1,
    createdAt: timestamp,
    updatedAt: timestamp,
  },
];

const rules = [
  {
    id: "rr-1",
    profileId: "rp-1",
    remark: "Private networks",
    enabled: true,
    outbound: "direct",
    domains: ["geosite:private"],
    ips: ["geoip:private", "10.0.0.0/8"],
    sort: 0,
    createdAt: timestamp,
    updatedAt: timestamp,
  },
  {
    id: "rr-2",
    profileId: "rp-1",
    remark: "Block ads",
    enabled: true,
    outbound: "block",
    domains: ["geosite:category-ads-all"],
    ips: [],
    sort: 1,
    createdAt: timestamp,
    updatedAt: timestamp,
  },
];

/** Profiles/rules returned by the mocked list commands; mutations update them. */
let listedProfiles: typeof profiles;
let listedRules: typeof rules;

describe("RoutingEditor", () => {
  afterEach(cleanup);

  beforeEach(() => {
    vi.clearAllMocks();
    listedProfiles = structuredClone(profiles);
    listedRules = structuredClone(rules);
    mockedInvoke.mockImplementation(async (command, _schema, args) => {
      if (command === "routing_profile_list") return listedProfiles as never;
      if (command === "routing_rule_list") {
        const profileId = (args as { profileId?: string } | undefined)?.profileId;
        return (profileId === "rp-1" ? listedRules : []) as never;
      }
      if (command === "routing_profile_create") {
        const name = (args as { name: string }).name;
        const created = { ...profiles[1], id: "rp-new", name, isActive: false };
        listedProfiles = [...listedProfiles, created];
        return created as never;
      }
      if (command === "routing_profile_update") {
        const patch = args as { id: string; name: string };
        listedProfiles = listedProfiles.map((profile) =>
          profile.id === patch.id ? { ...profile, name: patch.name } : profile,
        );
        return listedProfiles.find((profile) => profile.id === patch.id) as never;
      }
      if (command === "routing_profile_activate") {
        const id = (args as { id: string }).id;
        listedProfiles = listedProfiles.map((profile) => ({
          ...profile,
          isActive: profile.id === id,
        }));
        return listedProfiles.find((profile) => profile.id === id) as never;
      }
      if (command === "routing_profile_deactivate") {
        const id = (args as { id: string }).id;
        listedProfiles = listedProfiles.map((profile) =>
          profile.id === id ? { ...profile, isActive: false } : profile,
        );
        return null as never;
      }
      if (command === "routing_rules_replace") {
        return args as never;
      }
      return null as never;
    });
  });

  const expandFirstCardRules = async () => {
    const panel = screen.getAllByRole("button", { name: "Rules" })[0]!;
    fireEvent.click(panel);
  };

  it("adds a profile through the modal", async () => {
    render(<RoutingEditor />);
    expect(await screen.findAllByText("Bypass local")).toBeTruthy();

    fireEvent.click(screen.getByRole("button", { name: "Add Profile" }));
    const dialog = await screen.findByRole("dialog");
    fireEvent.change(
      dialog.querySelector('input[id="routing-profile-name"]') as HTMLInputElement,
      { target: { value: "New profile" } },
    );
    fireEvent.click(dialog.querySelector('button[aria-label="Confirm profile"]') as HTMLButtonElement);

    await waitFor(() =>
      expect(mockedInvoke).toHaveBeenCalledWith(
        "routing_profile_create",
        expect.anything(),
        { name: "New profile" },
      ),
    );
    expect(await screen.findAllByText("New profile")).toBeTruthy();
  });

  it("renames a profile via the pencil, sending only id and name", async () => {
    render(<RoutingEditor />);
    expect(await screen.findAllByText("Bypass local")).toBeTruthy();

    fireEvent.click(screen.getByRole("button", { name: "Rename Bypass local" }));
    const dialog = await screen.findByRole("dialog");
    const input = dialog.querySelector('input[id="routing-profile-name"]') as HTMLInputElement;
    fireEvent.change(input, { target: { value: "Renamed" } });
    fireEvent.click(dialog.querySelector('button[aria-label="Confirm profile"]') as HTMLButtonElement);

    await waitFor(() =>
      expect(mockedInvoke).toHaveBeenCalledWith(
        "routing_profile_update",
        expect.anything(),
        { id: "rp-1", name: "Renamed" },
      ),
    );
  });

  it("activates a profile exclusively through the switch", async () => {
    render(<RoutingEditor />);
    expect(await screen.findAllByText("Bypass local")).toBeTruthy();

    fireEvent.click(screen.getByRole("switch", { name: "Activate Proxy all" }));

    await waitFor(() =>
      expect(mockedInvoke).toHaveBeenCalledWith(
        "routing_profile_activate",
        expect.anything(),
        { id: "rp-2" },
      ),
    );
    await waitFor(() => {
      expect(
        screen.getByRole("switch", { name: "Activate Proxy all" }).getAttribute("data-state"),
      ).toBe("checked");
      expect(
        screen.getByRole("switch", { name: "Activate Bypass local" }).getAttribute("data-state"),
      ).toBe("unchecked");
    });
  });

  it("deactivates the active profile through the deactivate command", async () => {
    render(<RoutingEditor />);
    expect(await screen.findAllByText("Bypass local")).toBeTruthy();

    fireEvent.click(screen.getByRole("switch", { name: "Activate Bypass local" }));

    await waitFor(() =>
      expect(mockedInvoke).toHaveBeenCalledWith(
        "routing_profile_deactivate",
        expect.anything(),
        { id: "rp-1" },
      ),
    );
  });

  it("edits a rule in the modal and batch-saves the whole list", async () => {
    render(<RoutingEditor />);
    expect(await screen.findAllByText("Bypass local")).toBeTruthy();
    await expandFirstCardRules();
    expect(await screen.findByText("Private networks")).toBeTruthy();

    fireEvent.click(screen.getByRole("button", { name: "Edit Private networks" }));
    const dialog = await screen.findByRole("dialog");
    fireEvent.change(
      dialog.querySelector('input[id="routing-rule-remark"]') as HTMLInputElement,
      { target: { value: "Edited networks" } },
    );
    fireEvent.change(
      dialog.querySelector('select[id="routing-rule-outbound"]') as HTMLSelectElement,
      { target: { value: "proxy" } },
    );
    fireEvent.click(
      dialog.querySelector('button[aria-label="Confirm rule"]') as HTMLButtonElement,
    );

    const firstCard = screen.getAllByText("Bypass local")[0]!.closest("article")!;
    fireEvent.click(
      firstCard.querySelector('button[aria-label="Save rules"]') as HTMLButtonElement,
    );

    await waitFor(() =>
      expect(mockedInvoke).toHaveBeenCalledWith(
        "routing_rules_replace",
        expect.anything(),
        expect.objectContaining({
          profileId: "rp-1",
          rules: expect.arrayContaining([
            expect.objectContaining({
              id: "rr-1",
              remark: "Edited networks",
              outbound: "proxy",
              enabled: true,
              domains: ["geosite:private"],
              ips: ["geoip:private", "10.0.0.0/8"],
            }),
          ]),
        }),
      ),
    );
  });

  it("hides rules until the collapsible panel is opened", async () => {
    render(<RoutingEditor />);
    expect(await screen.findAllByText("Bypass local")).toBeTruthy();
    expect(screen.queryByText("Private networks")).toBeNull();

    await expandFirstCardRules();

    expect(await screen.findByText("Private networks")).toBeTruthy();
    expect(screen.getByText("Block ads")).toBeTruthy();
  });
});
