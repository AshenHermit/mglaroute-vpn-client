import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";
import defaults from "../../../apps/desktop/src-tauri/src/storage/defaults.json";
import {
  AntiDpiStatusSchema,
  ConnectionStateSchema,
  DEFAULT_SETTINGS,
  EVENTS,
  FeedServiceListSchema,
  FeedServiceSchema,
  ProfileSchema,
  ProbeResultSchema,
  ProbeServerEventSchema,
  RefreshResultSchema,
  RoutingProfileSchema,
  RoutingRuleSchema,
  ServiceProfileSchema,
  ServiceTestUrlSchema,
  SettingsPatchSchema,
  SettingsSchema,
  SubscriptionSchema,
  UpdateInfoSchema,
  UpdateProgressEventSchema,
} from "./index";

const timestamp = "2026-01-01T00:00:00Z";

describe("contract schemas", () => {
  it("parses a full subscription using camelCase payload fields", () => {
    const parsed = SubscriptionSchema.parse({
      id: "s",
      name: "sub",
      url: "https://x",
      enabled: true,
      status: "active",
      autoRefetchMinutes: 15,
      lastFetchedAt: null,
      lastError: null,
      userAgent: null,
      requestHeaders: null,
      sort: 0,
      createdAt: timestamp,
      updatedAt: timestamp,
    });
    expect(parsed).toMatchObject({
      id: "s",
      name: "sub",
      enabled: true,
      status: "active",
      autoRefetchMinutes: 15,
      lastFetchedAt: null,
    });
  });

  it("rejects snake_case payload fields and unknown status values", () => {
    const snakeCase = {
      id: "s",
      name: "sub",
      url: "https://x",
      enabled: true,
      status: "active",
      auto_refetch_minutes: 15,
      last_fetched_at: null,
      last_error: null,
      user_agent: null,
      request_headers: null,
      sort: 0,
      created_at: timestamp,
      updated_at: timestamp,
    };
    expect(() => SubscriptionSchema.parse(snakeCase)).toThrow();
    expect(() =>
      SubscriptionSchema.parse({
        ...snakeCase,
        autoRefetchMinutes: 15,
        lastFetchedAt: null,
        lastError: null,
        userAgent: null,
        requestHeaders: null,
        createdAt: timestamp,
        updatedAt: timestamp,
        status: "unknown",
      }),
    ).toThrow();
  });

  it("rejects a service profile with an empty name", () => {
    expect(() =>
      ServiceProfileSchema.parse({
        id: "sp",
        name: "",
        testUrls: ["https://www.youtube.com"],
        isEnabled: true,
        isDefault: false,
        createdAt: timestamp,
        updatedAt: timestamp,
      }),
    ).toThrow();
  });

  it("requires testUrls to be a canonical rich entry list", () => {
    const base = {
      id: "sp",
      name: "YouTube",
      isEnabled: true,
      isDefault: false,
      createdAt: timestamp,
      updatedAt: timestamp,
    };
    expect(ServiceProfileSchema.parse({ ...base, testUrls: [{ url: "https://www.youtube.com" }] }).testUrls).toEqual([
      {
        url: "https://www.youtube.com",
        deepProbe: true,
        customBytes: false,
        customSuccessCodes: false,
      },
    ]);
    expect(() =>
      ServiceProfileSchema.parse({ ...base, testUrls: ["https://www.youtube.com"] }),
    ).toThrow();
    expect(() => ServiceProfileSchema.parse({ ...base, testUrls: "not-json" })).toThrow();
  });

  it("parses rich service test URLs with defaults and bounds", () => {
    expect(
      ServiceProfileSchema.parse({
        id: "svc-1",
        name: "Test",
        testUrls: [{
          url: "https://example.com",
          deepProbe: false,
          customBytes: true,
          bodyBytes: 4096,
          customSuccessCodes: true,
          successCodes: "200,204",
        }],
        isEnabled: true,
        isDefault: false,
        createdAt: "2026-12-10T00:00:00.000Z",
        updatedAt: "2026-12-10T00:00:00.000Z",
      }).testUrls[0].deepProbe,
    ).toBe(false);

    expect(DEFAULT_SETTINGS.serviceDeepProbeEnabled).toBe(true);
    expect(SettingsPatchSchema.parse({ serviceDeepProbeEnabled: false })).toEqual({
      serviceDeepProbeEnabled: false,
    });
    expect(() =>
      ServiceTestUrlSchema.parse({
        url: "https://example.com",
        deepProbe: true,
        customBytes: true,
        bodyBytes: 1_048_577,
        customSuccessCodes: false,
      }),
    ).toThrow();
  });

  it("parses all remaining command payload shapes", () => {
    expect(
      ProfileSchema.parse({
        id: "p",
        subscriptionId: "s",
        serverId: "srv",
        link: "vless://x",
        remarks: null,
        protocol: "vless",
        address: "example.com",
        port: 443,
        rawConfig: "{}",
        present: true,
        tags: [],
        blacklisted: false,
        latencyMs: 12,
        reachable: true,
        checkedAt: timestamp,
        sortIndex: 10,
        createdAt: timestamp,
        updatedAt: timestamp,
      }).latencyMs,
    ).toBe(12);

    expect(
      SettingsSchema.parse({
        autoRefetchEnabled: true,
        refetchIntervalMinutes: 15,
        autoTestEnabled: true,
        testIntervalMinutes: 15,
        testCurrentServerEnabled: false,
        testCurrentServerIntervalSeconds: 30,
        testTimeoutMs: 5000,
        serviceDeepProbeEnabled: true,
        serviceProbeBodyBytes: 32768,
        serviceSuccessStatusCodes: "",
        autoReconnectEnabled: false,
        reconnectCooldownSeconds: 60,
        reconnectInstantOnFailedTest: false,
        pingUrl: "https://www.google.com/generate_204",
        localProxyPort: 10808,
        proxyExclusions: "[]",
        systemProxyEnabled: true,
      }).localProxyPort,
    ).toBe(10808);

    expect(
      SettingsSchema.parse({
        autoRefetchEnabled: true,
        refetchIntervalMinutes: 15,
        autoTestEnabled: true,
        testIntervalMinutes: 15,
        testCurrentServerEnabled: false,
        testCurrentServerIntervalSeconds: 30,
        testTimeoutMs: 5000,
        serviceDeepProbeEnabled: true,
        serviceProbeBodyBytes: 32768,
        serviceSuccessStatusCodes: "200,204",
        autoReconnectEnabled: true,
        reconnectCooldownSeconds: 60,
        reconnectInstantOnFailedTest: true,
        pingUrl: "https://www.google.com/generate_204",
        localProxyPort: 10808,
        proxyExclusions: "[]",
        systemProxyEnabled: true,
      }).reconnectInstantOnFailedTest,
    ).toBe(true);
    expect(SettingsPatchSchema.parse({ reconnectInstantOnFailedTest: false })).toEqual({
      reconnectInstantOnFailedTest: false,
    });
    expect(
      SettingsPatchSchema.parse({ testCurrentServerIntervalSeconds: 30 }),
    ).toEqual({ testCurrentServerIntervalSeconds: 30 });

    expect(SettingsPatchSchema.parse({ serviceProbeBodyBytes: 0 })).toEqual({
      serviceProbeBodyBytes: 0,
    });
    expect(SettingsPatchSchema.parse({ serviceProbeBodyBytes: 1048576 })).toEqual({
      serviceProbeBodyBytes: 1048576,
    });
    expect(() => SettingsPatchSchema.parse({ serviceProbeBodyBytes: "32768" })).toThrow();
    expect(() => SettingsPatchSchema.parse({ serviceProbeBodyBytes: 1.5 })).toThrow();

    expect(SettingsPatchSchema.parse({ serviceSuccessStatusCodes: "200,204" })).toEqual({
      serviceSuccessStatusCodes: "200,204",
    });
    expect(() => SettingsPatchSchema.parse({ serviceSuccessStatusCodes: 200 })).toThrow();

    for (const status of ["disconnected", "connecting", "connected", "faulted"] as const) {
      expect(
        ConnectionStateSchema.parse({ status, profileId: null, proxyPort: null }).status,
      ).toBe(status);
    }
    expect(
      ConnectionStateSchema.parse({
        status: "reconnecting",
        profileId: "profile-1",
        proxyPort: null,
      }).status,
    ).toBe("reconnecting");
    expect(() =>
      ConnectionStateSchema.parse({ status: "unknown", profileId: null, proxyPort: null }),
    ).toThrow();

    expect(
      RefreshResultSchema.parse({ added: 1, updated: 2, absent: 3, badLines: 4 }),
    ).toEqual({ added: 1, updated: 2, absent: 3, badLines: 4 });

    expect(ProbeResultSchema.parse({ tested: 5, sorted: 4, finishedAt: timestamp })).toEqual({
      tested: 5,
      sorted: 4,
      finishedAt: timestamp,
      cancelled: false,
    });
    expect(
      ProbeServerEventSchema.parse({
        profileId: "p-1",
        status: "done",
        latencyMs: 12,
        serviceResults: [{ serviceProfileId: "svc-1", reachable: true }],
      }),
    ).toEqual({
      profileId: "p-1",
      status: "done",
      latencyMs: 12,
      serviceResults: [{ serviceProfileId: "svc-1", reachable: true }],
      scope: "mass",
    });
    expect(
      ProbeServerEventSchema.parse({
        profileId: "p-2",
        status: "cancelled",
        latencyMs: null,
        serviceResults: [],
      }).status,
    ).toBe("cancelled");
    expect(
      ProbeServerEventSchema.parse({
        profileId: "p-3",
        status: "testing",
        latencyMs: null,
        serviceResults: [],
        scope: "current",
      }).scope,
    ).toBe("current");

    expect(
      ProfileSchema.parse({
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
        tags: ["cn"],
        blacklisted: false,
        latencyMs: null,
        reachable: false,
        checkedAt: null,
        sortIndex: 0,
        createdAt: timestamp,
        updatedAt: timestamp,
        serviceResults: [
          {
            serviceProfileId: "svc-1",
            name: "Active service",
            reachable: false,
            latencyMs: 123,
            failureCode: "body_too_short",
            message: "Response body was too short",
            checkedAt: timestamp,
          },
        ],
      }).serviceResults?.[0],
    ).toMatchObject({
      name: "Active service",
      latencyMs: 123,
      failureCode: "body_too_short",
      message: "Response body was too short",
    });

    expect(SettingsPatchSchema.parse({ autoTestEnabled: false })).toEqual({
      autoTestEnabled: false,
    });
    expect(() => SettingsPatchSchema.parse({ testTimeoutMs: "fast" })).toThrow();

    expect(AntiDpiStatusSchema.parse({ status: "unsupported" })).toEqual({
      status: "unsupported",
    });
    expect(() => AntiDpiStatusSchema.parse({ status: "enabled" })).toThrow();
  });

  it("requires server tags and blacklist state on profile payloads", () => {
    const base = {
      id: "p",
      subscriptionId: "s",
      serverId: "srv",
      link: "vless://x",
      remarks: null,
      protocol: "vless",
      address: "example.com",
      port: 443,
      rawConfig: "{}",
      present: true,
      latencyMs: 12,
      reachable: true,
      checkedAt: timestamp,
      sortIndex: 10,
      createdAt: timestamp,
      updatedAt: timestamp,
    };
    expect(
      ProfileSchema.parse({ ...base, tags: ["cn"], blacklisted: false }),
    ).toMatchObject({ tags: ["cn"], blacklisted: false });
    expect(ProfileSchema.safeParse({ ...base, blacklisted: false }).success).toBe(false);
    expect(ProfileSchema.safeParse({ ...base, tags: [] }).success).toBe(false);
  });

  it("parses a routing profile payload without enabled", () => {
    const profile = {
      id: "rp-1",
      name: "Bypass local",
      isActive: false,
      sort: 0,
      catchAllOutbound: "proxy",
      createdAt: timestamp,
      updatedAt: timestamp,
    };
    expect(RoutingProfileSchema.parse(profile)).toEqual(profile);
    expect(RoutingProfileSchema.safeParse({ ...profile, enabled: true }).success).toBe(true);
    expect(
      RoutingProfileSchema.safeParse({ ...profile, catchAllOutbound: "direct" }).success,
    ).toBe(true);
    expect(
      RoutingProfileSchema.safeParse({ ...profile, catchAllOutbound: "block" }).success,
    ).toBe(false);
    expect(
      RoutingProfileSchema.safeParse({
        id: "rp-1",
        name: "Bypass local",
        is_active: false,
        sort: 0,
        catchAllOutbound: "proxy",
        createdAt: timestamp,
        updatedAt: timestamp,
      }).success,
    ).toBe(false);
  });

  it("parses routing rules with proxy/direct/block and rejects unknown outbound", () => {
    const base = {
      id: "rr-1",
      profileId: "rp-1",
      remark: "Private networks",
      enabled: true,
      domains: ["reg.ru", "geosite:private"],
      ips: ["geoip:private", "10.0.0.0/8"],
      sort: 0,
      createdAt: timestamp,
      updatedAt: timestamp,
    };
    for (const outbound of ["proxy", "direct", "block"] as const) {
      expect(RoutingRuleSchema.parse({ ...base, outbound }).outbound).toBe(outbound);
    }
    expect(RoutingRuleSchema.parse({ ...base, outbound: "block" }).domains).toEqual([
      "reg.ru",
      "geosite:private",
    ]);
    expect(() => RoutingRuleSchema.parse({ ...base, outbound: "tunnel" })).toThrow();
  });

  it("parses update info with camelCase fields", () => {
    expect(UpdateInfoSchema.parse({
      version: "0.2.0",
      currentVersion: "0.1.0",
      notes: "fixes",
      pubDate: "2026-11-26T00:00:00Z",
      canInstallInApp: true,
      releaseUrl: "https://github.com/AshenHermit/mglaroute-vpn-client/releases/tag/v0.2.0",
    })).toMatchObject({ version: "0.2.0", canInstallInApp: true });
  });

  it("rejects snake_case update payloads and unknown progress phases", () => {
    expect(() => UpdateInfoSchema.parse({ version: "0.2.0", current_version: "0.1.0" })).toThrow();
    expect(() => UpdateProgressEventSchema.parse({ phase: "unknown", received: 1, total: null })).toThrow();
  });

  it("maps the update progress event name", () => {
    expect(EVENTS.updateProgress).toBe("update-progress");
  });

  it("parses public feed services and strips admin-only fields", () => {
    expect(
      FeedServiceSchema.parse({
        id: "svc-1",
        name: "YouTube",
        testUrls: ["https://secret.example"],
        isEnabled: true,
        isDefault: true,
      }),
    ).toEqual({ id: "svc-1", name: "YouTube" });
    expect(
      FeedServiceListSchema.parse([{ id: "svc-2", name: "Discord" }]),
    ).toEqual([{ id: "svc-2", name: "Discord" }]);
    expect(() => FeedServiceSchema.parse({ id: "svc-3" })).toThrow();
  });

  it("keeps settings_get payload field names in lockstep with Rust", () => {
    const rust = readFileSync(
      "../../apps/desktop/src-tauri/src/commands/settings.rs",
      "utf8",
    );
    const payloadStruct = rust.match(/pub struct SettingsPayload \{([\s\S]*?)\n\}/)?.[1];
    expect(payloadStruct).toBeDefined();

    const rustFields = [...payloadStruct!.matchAll(/(?:#\[serde\(rename = "([^"]+)"\)\]\s*)?pub (\w+):/g)]
      .map((match) => match[1] ?? match[2].replace(/_([a-z])/g, (_, c: string) => c.toUpperCase()))
      .sort();

    expect(rustFields).toEqual(Object.keys(SettingsSchema.shape).sort());
  });

  it("keeps DEFAULT_SETTINGS in lockstep with the embedded JSON defaults", () => {
    expect(SettingsSchema.safeParse(DEFAULT_SETTINGS).success).toBe(true);

    // One persisted key intentionally diverges from a mechanical snake_case
    // conversion: service_probe_deep_enabled -> serviceDeepProbeEnabled.
    const contractKeys: Record<string, string> = {
      service_probe_deep_enabled: "serviceDeepProbeEnabled",
    };
    const toCamelCase = (key: string) => contractKeys[key] ?? key.replace(/_([a-z])/g, (_, c: string) => c.toUpperCase());
    const source = defaults as Record<string, unknown>;
    const derived: Record<string, unknown> = {};
    for (const [key, value] of Object.entries(source)) derived[toCamelCase(key)] = value;

    expect(Object.keys(DEFAULT_SETTINGS).sort()).toEqual(Object.keys(derived).sort());
    expect(DEFAULT_SETTINGS).toEqual(derived);
  });
});
