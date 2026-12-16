import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import type { RoutingProfile, RoutingRule } from "@mglaroute/contracts";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

const setNoticeMock = vi.fn();
const fakeStore = {
  setNotice: setNoticeMock,
};

/** jsdom has no layout, so the Embla-backed wrapper is stubbed out entirely. */
const embla = vi.hoisted(() => ({ api: null as unknown }));

vi.mock("../../components/ui/carousel", async () => {
  const { createElement, useEffect } = await import("react");
  return {
    Carousel: ({
      children,
      apiRef,
      ...props
    }: {
      children: Parameters<typeof createElement>[2];
      apiRef?: (api: unknown) => void;
      [key: string]: unknown;
    }) => {
      useEffect(() => {
        apiRef?.(embla.api);
        return () => apiRef?.(undefined);
      }, [apiRef]);
      return createElement("div", { ...props, "data-slot": "carousel" }, children);
    },
    CarouselContent: ({ children }: { children: Parameters<typeof createElement>[2] }) =>
      createElement("div", null, children),
    CarouselItem: ({ children }: { children: Parameters<typeof createElement>[2] }) =>
      createElement("div", { "data-slot": "carousel-item" }, children),
    CarouselPrevious: () => null,
    CarouselNext: () => null,
  };
});

vi.mock("../../components/ui/dialog", async () => {
  const { createElement } = await import("react");
  return {
    Dialog: ({
      open,
      title,
      children,
      closeLabel = "Close dialog",
      onClose,
    }: {
      open: boolean;
      title: string;
      children: unknown;
      closeLabel?: string;
      onClose: () => void;
    }) =>
      open
        ? createElement(
            "div",
            { role: "dialog", "aria-label": title, "data-slot": "dialog-content" },
            createElement(
              "button",
              { type: "button", "aria-label": closeLabel, onClick: onClose },
              "×",
            ),
            children as Parameters<typeof createElement>[2],
          )
        : null,
  };
});

vi.mock("../../lib/invoke", () => ({ invoke: vi.fn() }));
vi.mock("../../stores/app.store", () => ({
  useAppStore: (selector: (store: Record<string, unknown>) => unknown) =>
    selector(fakeStore),
}));

import { invoke } from "../../lib/invoke";
import { RoutingEditor } from "./RoutingEditor";

// The rules list is `hidden` below `md`; jsdom has no media queries, so pin a
// desktop width or every `role="list"` query would fail.
Object.defineProperty(window, "innerWidth", { configurable: true, value: 1280 });

const mockedInvoke = vi.mocked(invoke);
const timestamp = "2026-12-10T00:00:00Z";

const profiles: RoutingProfile[] = [
  {
    id: "rp-1",
    name: "Bypass local",
    isActive: true,
    sort: 0,
    catchAllOutbound: "proxy",
    createdAt: timestamp,
    updatedAt: timestamp,
  },
  {
    id: "rp-2",
    name: "Proxy all",
    isActive: false,
    sort: 1,
    catchAllOutbound: "proxy",
    createdAt: timestamp,
    updatedAt: timestamp,
  },
];

const rules: RoutingRule[] = [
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

function createApi() {
  const api = {
    canScrollPrev: vi.fn(() => true),
    canScrollNext: vi.fn(() => true),
    scrollPrev: vi.fn(),
    scrollNext: vi.fn(),
    scrollTo: vi.fn(),
    on: vi.fn(),
    off: vi.fn(),
  };
  api.on.mockReturnValue(api);
  api.off.mockReturnValue(api);
  return api;
}

type RuleStore = { rows: () => RoutingRule[]; set: (rows: RoutingRule[]) => void };

let createdSeq = 0;

/** One fake backend; `store` lets a test observe reorder-driven mutations. */
function mockRouting(store?: RuleStore) {
  mockedInvoke.mockImplementation(async (command: string, args?: unknown) => {
    const payload = (args ?? {}) as Record<string, unknown>;
    switch (command) {
      case "routing_profile_list":
        return profiles as never;
      case "routing_rule_list":
        return (payload.profileId === "rp-1" ? (store?.rows() ?? rules) : []) as never;
      case "routing_profile_create":
        return { ...profiles[1], id: "rp-new", name: payload.name } as never;
      case "routing_profile_update":
        return { ...profiles[0], name: payload.name } as never;
      case "routing_profile_activate":
        return { ...profiles[1], isActive: true } as never;
      case "routing_rule_create": {
        createdSeq += 1;
        const created = {
          ...rules[0],
          id: `rr-new-${createdSeq}`,
          profileId: payload.profileId,
          remark: payload.remark,
          enabled: payload.enabled,
          outbound: payload.outbound,
          domains: payload.domains,
          ips: payload.ips,
        } as RoutingRule;
        if (store) store.set([...store.rows(), created]);
        return created as never;
      }
      case "routing_rule_update":
        return { ...rules[0], ...payload } as never;
      case "routing_rule_remove": {
        if (store) store.set(store.rows().filter((rule) => rule.id !== payload.id));
        return null as never;
      }
      case "routing_rule_reorder": {
        const rows = [...(store?.rows() ?? rules)];
        const from = rows.findIndex((rule) => rule.id === payload.id);
        const to = from + (payload.direction as number);
        if (from >= 0 && to >= 0 && to < rows.length) {
          const [moved] = rows.splice(from, 1);
          if (moved) rows.splice(to, 0, moved);
          store?.set(rows);
        }
        return null as never;
      }
      default:
        return null as never;
    }
  });
}

const commands = () => mockedInvoke.mock.calls.map(([command]) => command);

const countCalls = (command: string) =>
  mockedInvoke.mock.calls.filter(([name]) => name === command).length;

async function openEdit() {
  render(<RoutingEditor />);
  await screen.findByText("Bypass local");
  fireEvent.click(screen.getByRole("button", { name: "Edit Bypass local" }));
  return screen.findByRole("dialog");
}

async function openAdd() {
  render(<RoutingEditor />);
  await screen.findByText("Bypass local");
  // The dialog's own submit button carries the same label.
  fireEvent.click(
    screen.getAllByRole("button", { name: "Add profile" })[0] as HTMLElement,
  );
  return screen.findByRole("dialog");
}
describe("RoutingEditor", () => {
  afterEach(cleanup);

  beforeEach(() => {
    vi.clearAllMocks();
    embla.api = createApi();
    mockRouting();
  });

  it("renders one card per profile with a single active switch and no inline rules", async () => {
    render(<RoutingEditor />);
    expect(await screen.findByText("Bypass local")).toBeTruthy();
    expect(screen.getByText("Proxy all")).toBeTruthy();

    expect(
      screen
        .getByRole("switch", { name: "Enable Bypass local" })
        .getAttribute("aria-checked"),
    ).not.toBe("false");
    expect(
      screen.getByRole("switch", { name: "Enable Proxy all" }).getAttribute("aria-checked"),
    ).toBe("false");

    expect(screen.getAllByRole("switch")).toHaveLength(2);
    expect(screen.queryByText("Private networks")).toBeNull();
    expect(screen.queryByRole("table")).toBeNull();
    expect(commands()).not.toContain("routing_rule_list");
  });

  it("activates a profile through routing_profile_activate only", async () => {
    render(<RoutingEditor />);
    expect(await screen.findByText("Bypass local")).toBeTruthy();

    fireEvent.click(screen.getByRole("switch", { name: "Enable Proxy all" }));

    await waitFor(() =>
      expect(mockedInvoke).toHaveBeenCalledWith("routing_profile_activate", {
        id: "rp-2",
        activate: true,
      }),
    );
    const profileCalls = mockedInvoke.mock.calls.filter(([command]) =>
      command.startsWith("routing_profile_") && command !== "routing_profile_list",
    );
    expect(profileCalls.map(([command]) => command)).toEqual([
      "routing_profile_activate",
    ]);
  });

  it("deactivates the active profile through routing_profile_activate", async () => {
    render(<RoutingEditor />);
    expect(await screen.findByText("Bypass local")).toBeTruthy();

    fireEvent.click(screen.getByRole("switch", { name: "Enable Bypass local" }));

    await waitFor(() =>
      expect(mockedInvoke).toHaveBeenCalledWith("routing_profile_activate", {
        id: "rp-1",
        activate: false,
      }),
    );
    expect(countCalls("routing_profile_list")).toBe(2);
    expect(commands()).not.toContain("routing_profile_deactivate");
  });

  it("shows a safe notice when activation fails", async () => {
    render(<RoutingEditor />);
    expect(await screen.findByText("Bypass local")).toBeTruthy();
    mockedInvoke.mockRejectedValueOnce(new Error("sqlite os error: native"));

    fireEvent.click(screen.getByRole("switch", { name: "Enable Proxy all" }));

    await waitFor(() =>
      expect(setNoticeMock).toHaveBeenCalledWith(
        "Could not activate routing profile",
        "error",
      ),
    );
    expect(screen.queryByText(/sqlite os error/)).toBeNull();
  });

  it("adds a profile with rules in order", async () => {
    const modal = await openAdd();
    expect((screen.getByLabelText("Profile name") as HTMLInputElement).value).toBe("");
    expect(within(modal).queryByRole("listitem")).toBeNull();

    fireEvent.change(screen.getByLabelText("Profile name"), {
      target: { value: "New profile" },
    });
    fireEvent.change(screen.getByLabelText("Catch-all outbound"), {
      target: { value: "direct" },
    });
    fireEvent.click(screen.getByRole("button", { name: "Add rule" }));
    fireEvent.change(screen.getByLabelText("Remark"), {
      target: { value: "Custom" },
    });
    fireEvent.change(screen.getByLabelText("Domains"), {
      target: { value: "reg.ru\ngeosite:private" },
    });
    fireEvent.change(screen.getByLabelText("IP / CIDR"), {
      target: { value: "geoip:private\n10.0.0.0/8" },
    });
    fireEvent.change(screen.getByLabelText("Outbound"), {
      target: { value: "block" },
    });
    fireEvent.click(screen.getByRole("button", { name: "Add rule" }));
    fireEvent.change(screen.getByLabelText("Remark"), {
      target: { value: "Second" },
    });
    fireEvent.click(screen.getByTestId("save-routing-profile"));

    await waitFor(() =>
      expect(mockedInvoke).toHaveBeenCalledWith("routing_profile_create", {
        name: "New profile",
        catchAllOutbound: "direct",
      }),
    );
    await waitFor(() =>
      expect(mockedInvoke).toHaveBeenCalledWith("routing_rule_create", {
        profileId: "rp-new",
        remark: "Second",
        enabled: true,
        outbound: "proxy",
        domains: [],
        ips: [],
      }),
    );
    expect(mockedInvoke).toHaveBeenCalledWith("routing_rule_create", {
      profileId: "rp-new",
      remark: "Custom",
      enabled: true,
      outbound: "block",
      domains: ["reg.ru", "geosite:private"],
      ips: ["geoip:private", "10.0.0.0/8"],
    });

    const order = commands();
    expect(order.indexOf("routing_profile_create")).toBeLessThan(
      order.indexOf("routing_rule_create"),
    );
    expect(countCalls("routing_rule_create")).toBe(2);
    expect(countCalls("routing_profile_list")).toBe(2);
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  });

  it("requires a name and allows zero rules", async () => {
    await openAdd();

    fireEvent.click(screen.getByTestId("save-routing-profile"));
    expect(await screen.findByText("Enter a profile name.")).toBeTruthy();
    expect(commands()).not.toContain("routing_profile_create");

    fireEvent.change(screen.getByLabelText("Profile name"), {
      target: { value: "Empty" },
    });
    fireEvent.click(screen.getByTestId("save-routing-profile"));

    await waitFor(() =>
      expect(mockedInvoke).toHaveBeenCalledWith("routing_profile_create", {
        name: "Empty",
        catchAllOutbound: "proxy",
      }),
    );
    expect(commands()).not.toContain("routing_rule_create");
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  });

  it("opens the edit dialog prefilled and shows the selected rule", async () => {
    const modal = await openEdit();

    expect(mockedInvoke).toHaveBeenCalledWith("routing_rule_list", {
      profileId: "rp-1",
    });
    expect((screen.getByLabelText("Profile name") as HTMLInputElement).value).toBe(
      "Bypass local",
    );
    const list = await waitFor(() => {
      const found = within(modal).getByRole("list", { name: "Rules" });
      expect(within(found).getAllByRole("listitem").length).toBeGreaterThan(0);
      return found;
    });
    const items = within(list).getAllByRole("listitem");
    expect(items).toHaveLength(2);
    expect(within(items[0] as HTMLElement).getByText("Private networks")).toBeTruthy();
    expect(within(items[0] as HTMLElement).getByText("direct")).toBeTruthy();
    expect(within(items[0] as HTMLElement).getByText("1 domains")).toBeTruthy();
    expect(within(items[0] as HTMLElement).getByText("2 IPs")).toBeTruthy();
    expect((items[0] as HTMLElement).getAttribute("aria-current")).toBe("true");

    expect((screen.getByLabelText("Remark") as HTMLInputElement).value).toBe(
      "Private networks",
    );
    expect((screen.getByLabelText("Outbound") as HTMLSelectElement).value).toBe(
      "direct",
    );

    fireEvent.click(within(list).getByRole("button", { name: "Block ads" }));
    expect((screen.getByLabelText("Remark") as HTMLInputElement).value).toBe(
      "Block ads",
    );
    expect((screen.getByLabelText("Outbound") as HTMLSelectElement).value).toBe(
      "block",
    );
    expect(
      (within(list).getAllByRole("listitem")[1] as HTMLElement).getAttribute(
        "aria-current",
      ),
    ).toBe("true");
  });

  it("persists a saved rule toggle immediately and restores it on failure", async () => {
    const modal = await openEdit();
    const list = await waitFor(() => {
      const found = within(modal).getByRole("list", { name: "Rules" });
      expect(within(found).getAllByRole("listitem").length).toBeGreaterThan(0);
      return found;
    });
    const firstItem = () => within(list).getAllByRole("listitem")[0] as HTMLElement;
    const toggle = () =>
      within(firstItem()).getByRole("switch", { name: "Enable Private networks" });
    // Radix toggles internally, so drive it until the rendered state settles.
    const setChecked = async (checked: boolean) => {
      if (toggle().getAttribute("aria-checked") !== String(checked)) {
        fireEvent.click(toggle());
      }
      await waitFor(() => expect(toggle().getAttribute("aria-checked")).toBe(String(checked)));
    };

    await setChecked(false);

    await waitFor(() =>
      expect(mockedInvoke).toHaveBeenCalledWith("routing_rule_update", {
        id: "rr-1",
        remark: "Private networks",
        enabled: false,
        outbound: "direct",
        domains: ["geosite:private"],
        ips: ["geoip:private", "10.0.0.0/8"],
      }),
    );
    expect(toggle().getAttribute("aria-checked")).toBe("false");

    mockedInvoke.mockRejectedValueOnce(new Error("sqlite os error: native"));
    await setChecked(true);

    await waitFor(() =>
      expect(setNoticeMock).toHaveBeenCalledWith(
        "Could not update routing rule",
        "error",
      ),
    );
    expect(countCalls("routing_rule_create")).toBe(0);
    expect(countCalls("routing_rule_reorder")).toBe(0);
  });

  it("keeps a draft toggle local until Save", async () => {
    const modal = await openEdit();
    const list = await waitFor(() => {
      const found = within(modal).getByRole("list", { name: "Rules" });
      expect(within(found).getAllByRole("listitem").length).toBeGreaterThan(0);
      return found;
    });

    fireEvent.click(screen.getByRole("button", { name: "Add rule" }));
    expect((screen.getByLabelText("Remark") as HTMLInputElement).value).toBe("");
    const draftItem = () => within(list).getAllByRole("listitem")[2] as HTMLElement;
    const draftToggle = () =>
      within(draftItem()).getByRole("switch", { name: "Enable rule 3" });

    fireEvent.click(draftToggle());

    expect(draftToggle().getAttribute("aria-checked")).toBe("false");
    expect(commands()).not.toContain("routing_rule_update");
  });

  it("updates, creates and removes only changed rules, then reorders", async () => {
    const rows = [...rules];
    mockRouting({ rows: () => rows, set: (next) => rows.splice(0, rows.length, ...next) });
    const modal = await openEdit();
    const list = await waitFor(() => {
      const found = within(modal).getByRole("list", { name: "Rules" });
      expect(within(found).getAllByRole("listitem").length).toBeGreaterThan(0);
      return found;
    });

    fireEvent.click(within(list).getByRole("button", { name: "Block ads" }));
    fireEvent.click(screen.getByRole("button", { name: "Remove rule" }));
    expect(within(list).getAllByRole("listitem")).toHaveLength(1);

    fireEvent.click(screen.getByRole("button", { name: "Add rule" }));
    fireEvent.change(screen.getByLabelText("Remark"), {
      target: { value: "Fresh" },
    });

    fireEvent.click(within(list).getByRole("button", { name: "Private networks" }));
    fireEvent.click(screen.getByRole("button", { name: "Move down" }));
    const order = within(list)
      .getAllByRole("listitem")
      .map((item) => item.textContent ?? "");
    expect(order[0]).toContain("Fresh");
    expect(order[1]).toContain("Private networks");

    fireEvent.click(screen.getByRole("button", { name: "Save changes" }));

    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect(mockedInvoke).toHaveBeenCalledWith("routing_profile_update", {
      id: "rp-1",
      name: "Bypass local",
      catchAllOutbound: "proxy",
    });
    expect(mockedInvoke).toHaveBeenCalledWith("routing_rule_create", {
      profileId: "rp-1",
      remark: "Fresh",
      enabled: true,
      outbound: "proxy",
      domains: [],
      ips: [],
    });
    expect(mockedInvoke).toHaveBeenCalledWith("routing_rule_remove", {
      id: "rr-2",
    });
    expect(countCalls("routing_rule_reorder")).toBe(1);
    expect(mockedInvoke).toHaveBeenCalledWith(
      "routing_rule_reorder",
      expect.objectContaining({ direction: -1 }),
    );
    expect(commands()).not.toContain("routing_rule_update");
    expect(commands()).not.toContain("routing_profile_create");
    expect(countCalls("routing_profile_list")).toBe(2);
  });

  it("moves a rule several positions with repeated one-step reorders", async () => {
    const rows = [
      ...rules,
      { ...rules[0], id: "rr-3", remark: "Third", sort: 2 } as RoutingRule,
    ];
    mockRouting({ rows: () => rows, set: (next) => rows.splice(0, rows.length, ...next) });
    const modal = await openEdit();
    const list = await waitFor(() => {
      const found = within(modal).getByRole("list", { name: "Rules" });
      expect(within(found).getAllByRole("listitem")).toHaveLength(3);
      return found;
    });

    fireEvent.click(within(list).getByRole("button", { name: "Private networks" }));
    fireEvent.click(screen.getByRole("button", { name: "Move down" }));
    fireEvent.click(screen.getByRole("button", { name: "Move down" }));
    fireEvent.click(screen.getByRole("button", { name: "Save changes" }));

    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect(countCalls("routing_rule_reorder")).toBe(2);
    expect(rows.map((rule) => rule.id)).toEqual(["rr-2", "rr-3", "rr-1"]);
  });

  it("keeps the dialog open with a safe notice when Save fails", async () => {
    await openEdit();
    mockedInvoke.mockRejectedValueOnce(new Error("sqlite os error: native"));

    fireEvent.click(screen.getByRole("button", { name: "Save changes" }));

    await waitFor(() =>
      expect(setNoticeMock).toHaveBeenCalledWith(
        "Could not save routing profile",
        "error",
      ),
    );
    expect(screen.getByRole("dialog")).toBeTruthy();
    expect(screen.queryByText(/sqlite os error/)).toBeNull();
    expect(countCalls("routing_profile_list")).toBe(1);
  });

  it("selects rules from the narrow carousel and scrolls to them", async () => {
    const api = createApi();
    embla.api = api;
    await openEdit();

    const carousel = screen.getByRole("region", { name: "Rules carousel" });
    const slides = carousel.querySelectorAll<HTMLElement>('[data-slot="carousel-item"]');
    expect(slides).toHaveLength(2);
    const first = slides[0] as HTMLElement;
    const second = slides[1] as HTMLElement;
    expect(
      within(first)
        .getByRole("button", { name: "Private networks" })
        .getAttribute("aria-current"),
    ).toBe("true");

    fireEvent.click(within(second).getByRole("button", { name: "Block ads" }));

    expect(api.scrollTo).toHaveBeenCalledWith(1);
    expect(
      within(second)
        .getByRole("button", { name: "Block ads" })
        .getAttribute("aria-current"),
    ).toBe("true");
    expect((screen.getByLabelText("Remark") as HTMLInputElement).value).toBe(
      "Block ads",
    );

    fireEvent.click(
      within(first).getByRole("switch", { name: "Enable Private networks" }),
    );
    await waitFor(() =>
      expect(mockedInvoke).toHaveBeenCalledWith(
        "routing_rule_update",
        expect.objectContaining({ id: "rr-1", enabled: false }),
      ),
    );
  });

  it("removes a profile and re-fetches the list", async () => {
    render(<RoutingEditor />);
    expect(await screen.findByText("Bypass local")).toBeTruthy();

    fireEvent.click(screen.getByRole("button", { name: "Delete Proxy all" }));

    await waitFor(() =>
      expect(mockedInvoke).toHaveBeenCalledWith("routing_profile_remove", {
        id: "rp-2",
      }),
    );
    expect(countCalls("routing_profile_list")).toBe(2);
  });
});
