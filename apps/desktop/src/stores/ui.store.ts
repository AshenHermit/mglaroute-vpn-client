import { create } from "zustand";
import { persist } from "zustand/middleware";

/**
 * Server list filter. `subscriptionId` is only set for `kind: "subscription"`;
 * `tag` is only set for `kind: "tag"`.
 */
export type ServerFilter = {
  kind: "all" | "favorites" | "reachable" | "subscription" | "tag" | "blacklisted";
  subscriptionId?: string;
  tag?: string;
};

export type SettingsTab =
  | "subscriptions"
  | "serviceProfiles"
  | "routing"
  | "settings"
  | "updates";

const SETTINGS_TABS: ReadonlyArray<SettingsTab> = [
  "subscriptions",
  "serviceProfiles",
  "routing",
  "settings",
  "updates",
];

const isSettingsTab = (value: unknown): value is SettingsTab =>
  typeof value === "string" && SETTINGS_TABS.includes(value as SettingsTab);

export type UiStore = {
  favorites: string[];
  filter: ServerFilter;
  settingsTab: SettingsTab;
  toggleFavorite: (id: string) => void;
  setFilter: (filter: ServerFilter) => void;
  setSettingsTab: (tab: SettingsTab) => void;
};

/**
 * UI preferences only. Persist exactly the three non-secret keys below via
 * `partialize`: never subscription URLs/links, credentials, raw config, or
 * any other durable data owned by Rust.
 */
export const useUiStore = create<UiStore>()(
  persist(
    (set) => ({
      favorites: [],
      filter: { kind: "all" },
      settingsTab: "subscriptions",
      toggleFavorite: (id) =>
        set((state) => ({
          favorites: state.favorites.includes(id)
            ? state.favorites.filter((favorite) => favorite !== id)
            : [...state.favorites, id],
        })),
      setFilter: (filter) => set({ filter }),
      setSettingsTab: (settingsTab) => set({ settingsTab }),
    }),
    {
      name: "mglaroute-ui",
      partialize: (state) => ({
        favorites: state.favorites,
        filter: state.filter,
        settingsTab: state.settingsTab,
      }),
      merge: (persisted, current) => {
        const saved = persisted as Partial<UiStore> | undefined;
        return {
          ...current,
          ...saved,
          settingsTab: isSettingsTab(saved?.settingsTab) ? saved.settingsTab : "subscriptions",
        };
      },
    },
  ),
);
