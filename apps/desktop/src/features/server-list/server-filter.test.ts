import type { Profile } from "@mglaroute/contracts";
import { describe, expect, it } from "vitest";
import { filterProfiles } from "./server-filter";

function profile(overrides: Partial<Profile> = {}): Profile {
  return {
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
    latencyMs: 10,
    reachable: true,
    checkedAt: null,
    sortIndex: 0,
    createdAt: "2026-11-24T00:00:00Z",
    updatedAt: "2026-11-24T00:00:00Z",
    ...overrides,
  };
}

function ids(profiles: Profile[]): string[] {
  return profiles.map((item) => item.id);
}

describe("filterProfiles", () => {
  it("all excludes blacklisted profiles", () => {
    const profiles = [
      profile(),
      profile({ id: "p-2" }),
      profile({ id: "blocked", blacklisted: true }),
    ];
    expect(ids(filterProfiles(profiles, { kind: "all" }, []))).toEqual(["p-1", "p-2"]);
  });

  it("favorites returns only ids in the favorites array and excludes blacklisted", () => {
    const profiles = [
      profile(),
      profile({ id: "p-2", subscriptionId: "sub-2" }),
      profile({ id: "p-3" }),
      profile({ id: "p-4", blacklisted: true }),
    ];
    const result = filterProfiles(profiles, { kind: "favorites" }, [
      "p-2",
      "p-3",
      "p-4",
    ]);
    expect(ids(result)).toEqual(["p-2", "p-3"]);
  });

  it("subscription returns only matching subscriptionId profiles", () => {
    const profiles = [
      profile(),
      profile({ id: "p-2", subscriptionId: "sub-2" }),
      profile({ id: "p-3", subscriptionId: "sub-2" }),
      profile({ id: "p-4", subscriptionId: "sub-2", blacklisted: true }),
    ];
    const result = filterProfiles(
      profiles,
      { kind: "subscription", subscriptionId: "sub-2" },
      [],
    );
    expect(ids(result)).toEqual(["p-2", "p-3"]);
  });

  it("reachable keeps only positive latency and reachable profiles", () => {
    const profiles = [
      profile({ id: "p-fast", latencyMs: 10, reachable: true }),
      profile({ id: "p-slow", latencyMs: 0, reachable: true }),
      profile({ id: "p-negative", latencyMs: -1, reachable: true }),
      profile({ id: "p-unreachable", latencyMs: 12, reachable: false }),
      profile({ id: "p-untested", latencyMs: null, reachable: false }),
      profile({ id: "p-blocked", latencyMs: 10, reachable: true, blacklisted: true }),
    ];
    expect(ids(filterProfiles(profiles, { kind: "reachable" }, []))).toEqual(["p-fast"]);
  });

  it("excludes a profile with null latency and reachable false", () => {
    const untested = profile({ latencyMs: null, reachable: false });
    expect(filterProfiles([untested], { kind: "reachable" }, [])).toEqual([]);
  });

  it("tag returns only profiles containing the exact tag", () => {
    const profiles = [
      profile({ id: "p-1", tags: ["work", "cn"] }),
      profile({ id: "p-2", tags: ["work"] }),
      profile({ id: "p-3", tags: [] }),
      profile({ id: "p-4", tags: ["work"], blacklisted: true }),
    ];
    expect(ids(filterProfiles(profiles, { kind: "tag", tag: "work" }, []))).toEqual([
      "p-1",
      "p-2",
    ]);
  });

  it("blacklisted returns only blacklisted profiles", () => {
    const profiles = [
      profile(),
      profile({ id: "p-2", blacklisted: true }),
      profile({ id: "p-3", blacklisted: true }),
    ];
    expect(ids(filterProfiles(profiles, { kind: "blacklisted" }, []))).toEqual([
      "p-2",
      "p-3",
    ]);
  });

  it("returns no profiles for an unknown subscription id", () => {
    const profiles = [profile(), profile({ id: "p-2" })];
    expect(
      filterProfiles(
        profiles,
        { kind: "subscription", subscriptionId: "sub-missing" },
        [],
      ),
    ).toEqual([]);
  });
});
