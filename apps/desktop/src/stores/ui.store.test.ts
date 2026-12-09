import { beforeEach, describe, expect, it } from "vitest";
import { useUiStore, type ServerFilter } from "./ui.store";

const defaults = {
  favorites: [] as string[],
  filter: { kind: "all" } as ServerFilter,
  settingsTab: "subscriptions" as const,
};

describe("ui store", () => {
  beforeEach(() => {
    localStorage.clear();
    useUiStore.setState({ ...defaults });
  });

  it("starts with non-secret defaults", () => {
    const state = useUiStore.getState();
    expect(state.favorites).toEqual([]);
    expect(state.filter.kind).toBe("all");
    expect(state.settingsTab).toBe("subscriptions");
  });

  it("toggleFavorite adds then removes an id", () => {
    useUiStore.getState().toggleFavorite("p-1");
    expect(useUiStore.getState().favorites).toEqual(["p-1"]);

    useUiStore.getState().toggleFavorite("p-1");
    expect(useUiStore.getState().favorites).toEqual([]);
  });

  it("setFilter replaces the previous filter", () => {
    const first: ServerFilter = { kind: "subscription", subscriptionId: "sub-1" };
    const second: ServerFilter = { kind: "reachable" };

    useUiStore.getState().setFilter(first);
    expect(useUiStore.getState().filter).toEqual(first);

    useUiStore.getState().setFilter(second);
    expect(useUiStore.getState().filter).toEqual(second);
  });

  it("persists only non-secret keys", () => {
    useUiStore.getState().toggleFavorite("p-1");
    useUiStore.getState().setFilter({ kind: "subscription", subscriptionId: "sub-1" });
    useUiStore.getState().setSettingsTab("routing");

    const raw = localStorage.getItem("mglaroute-ui");
    expect(raw).not.toBeNull();
    const persisted = JSON.parse(raw as string) as { state: Record<string, unknown> };
    expect(Object.keys(persisted.state).sort()).toEqual(["favorites", "filter", "settingsTab"]);
    expect(persisted.state.favorites).toEqual(["p-1"]);
    expect(persisted.state.filter).toEqual({
      kind: "subscription",
      subscriptionId: "sub-1",
    });
    expect(persisted.state.settingsTab).toBe("routing");
    expect(raw).not.toContain("vless://");
    expect(raw).not.toContain("rawConfig");
  });

  it("remembers the last settings tab", async () => {
    useUiStore.getState().setSettingsTab("routing");
    await useUiStore.persist.rehydrate();

    expect(useUiStore.getState().settingsTab).toBe("routing");
  });

  it("falls back to subscriptions for an invalid stored tab", async () => {
    useUiStore.setState({ settingsTab: "routing" });
    localStorage.setItem(
      "mglaroute-ui",
      JSON.stringify({ state: { settingsTab: "removed-tab" } }),
    );

    await useUiStore.persist.rehydrate();

    expect(useUiStore.getState().settingsTab).toBe("subscriptions");
  });
});
