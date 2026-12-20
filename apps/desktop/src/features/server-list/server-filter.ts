import type { Profile } from "@mglaroute/contracts";
import type { ServerFilter } from "../../stores/ui.store";

/**
 * Pure view filter. Sorting stays in `ServerTable`; no profile or secret is
 * mutated, persisted or logged here.
 */
export function filterProfiles(
  profiles: Profile[],
  filter: ServerFilter,
  favorites: string[],
): Profile[] {
  const visible =
    filter.kind === "blacklisted"
      ? profiles.filter((profile) => profile.blacklisted)
      : profiles.filter((profile) => !profile.blacklisted);

  switch (filter.kind) {
    case "all":
      return visible;
    case "favorites": {
      const ids = new Set(favorites);
      return visible.filter((profile) => ids.has(profile.id));
    }
    case "subscription":
      return filter.subscriptionId
        ? visible.filter((profile) => profile.subscriptionId === filter.subscriptionId)
        : [];
    case "reachable":
      return visible.filter(
        (profile) =>
          profile.latencyMs !== null &&
          profile.latencyMs > 0 &&
          profile.reachable === true,
      );
    case "tag":
      return filter.tag
        ? visible.filter((profile) => profile.tags.includes(filter.tag ?? ""))
        : [];
    case "blacklisted":
      return visible;
  }
}
