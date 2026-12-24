import { z } from "zod";
import defaults from "../../../apps/desktop/src-tauri/src/storage/defaults.json";

// Rust emits camelCase payload keys via #[serde(rename_all = "camelCase")].
// Timestamps are ISO-8601 strings from chrono's serde implementation.
const timestamp = z.string();

// Per-URL overrides for service profile test URLs. Rich entries are canonical;
// legacy flat strings are decoded by the Rust command layer before reaching TS.
export const ServiceTestUrlSchema = z.object({
  url: z.string(),
  deepProbe: z.boolean().default(true),
  customBytes: z.boolean().default(false),
  bodyBytes: z.number().int().min(0).max(1_048_576).optional(),
  customSuccessCodes: z.boolean().default(false),
  successCodes: z.string().optional(),
});
export type ServiceTestUrl = z.infer<typeof ServiceTestUrlSchema>;

export const ServiceTestUrlsSchema = z.array(ServiceTestUrlSchema);

export const SubscriptionSchema = z.object({
  id: z.string(),
  name: z.string(),
  url: z.string(),
  enabled: z.boolean(),
  status: z.enum(["active", "inactive", "error"]),
  autoRefetchMinutes: z.number().int(),
  lastFetchedAt: z.string().nullable(),
  lastError: z.string().nullable(),
  userAgent: z.string().nullable(),
  requestHeaders: z.string().nullable(),
  sort: z.number().int(),
  createdAt: timestamp,
  updatedAt: timestamp,
});
export type Subscription = z.infer<typeof SubscriptionSchema>;

export const FeedServiceSchema = z.object({
  id: z.string(),
  name: z.string(),
});
export type FeedService = z.infer<typeof FeedServiceSchema>;

export const FeedServiceListSchema = z.array(FeedServiceSchema);

export const ProfileServiceResultSchema = z.object({
  serviceProfileId: z.string(),
  name: z.string(),
  reachable: z.boolean(),
  latencyMs: z.number().int().nullable().optional(),
  failureCode: z.string().nullable().optional(),
  message: z.string().nullable().optional(),
  checkedAt: timestamp.nullable().optional(),
});
export type ProfileServiceResult = z.infer<typeof ProfileServiceResultSchema>;

export const ServerTagSchema = z.string().min(1).max(64);
export type ServerTag = z.infer<typeof ServerTagSchema>;

export const ProfileSchema = z.object({
  id: z.string(),
  subscriptionId: z.string(),
  serverId: z.string(),
  link: z.string(),
  remarks: z.string().nullable(),
  protocol: z.string().nullable(),
  address: z.string().nullable(),
  port: z.number().int().nullable(),
  rawConfig: z.string(),
  present: z.boolean(),
  tags: z.array(ServerTagSchema),
  blacklisted: z.boolean(),
  latencyMs: z.number().int().nullable(),
  reachable: z.boolean(),
  checkedAt: z.string().nullable(),
  serviceResults: z.array(ProfileServiceResultSchema).optional(),
  sortIndex: z.number().int(),
  createdAt: timestamp,
  updatedAt: timestamp,
});
export type Profile = z.infer<typeof ProfileSchema>;

export const ServiceProfileSchema = z.object({
  id: z.string(),
  name: z.string().min(1),
  testUrls: ServiceTestUrlsSchema,
  isEnabled: z.boolean(),
  isDefault: z.boolean(),
  createdAt: timestamp,
  updatedAt: timestamp,
});
export type ServiceProfile = z.infer<typeof ServiceProfileSchema>;

const testConcurrency = z.number().int().min(1).max(20);

export const RoutingProfileSchema = z.object({
  id: z.string(),
  name: z.string(),
  isActive: z.boolean(),
  sort: z.number().int(),
  catchAllOutbound: z.enum(["proxy", "direct"]),
  createdAt: timestamp,
  updatedAt: timestamp,
});
export type RoutingProfile = z.infer<typeof RoutingProfileSchema>;

export const RoutingRuleSchema = z.object({
  id: z.string(),
  profileId: z.string(),
  remark: z.string(),
  enabled: z.boolean(),
  outbound: z.enum(["proxy", "direct", "block"]),
  domains: z.array(z.string()),
  ips: z.array(z.string()),
  sort: z.number().int(),
  createdAt: timestamp,
  updatedAt: timestamp,
});
export type RoutingRule = z.infer<typeof RoutingRuleSchema>;

export const SettingsSchema = z.object({
  autoRefetchEnabled: z.boolean(),
  refetchIntervalMinutes: z.number().int(),
  autoTestEnabled: z.boolean(),
  testIntervalMinutes: z.number().int(),
  testCurrentServerEnabled: z.boolean(),
  testCurrentServerIntervalSeconds: z.number().int(),
  testTimeoutMs: z.number().int(),
  serviceDeepProbeEnabled: z.boolean(),
  serviceProbeBodyBytes: z.number().int(),
  serviceSuccessStatusCodes: z.string(),
  // Default keeps older callers valid; settings_get always returns the field.
  testConcurrency: testConcurrency.default(defaults.test_concurrency),
  autoReconnectEnabled: z.boolean(),
  reconnectCooldownSeconds: z.number().int(),
  reconnectInstantOnFailedTest: z.boolean(),
  pingUrl: z.string(),
  localProxyPort: z.number().int(),
  proxyExclusions: z.string(),
  systemProxyEnabled: z.boolean(),
});
export type Settings = z.infer<typeof SettingsSchema>;

/**
 * App-wide settings defaults. Sourced from the same JSON file Rust embeds via
 * include_str!, so editing one file changes defaults for both languages.
 * Keys are converted from the JSON's snake_case to the camelCase contract shape.
 */
export const DEFAULT_SETTINGS: Settings = {
  autoRefetchEnabled: defaults.auto_refetch_enabled,
  refetchIntervalMinutes: defaults.refetch_interval_minutes,
  autoTestEnabled: defaults.auto_test_enabled,
  testIntervalMinutes: defaults.test_interval_minutes,
  testCurrentServerEnabled: defaults.test_current_server_enabled,
  testCurrentServerIntervalSeconds: defaults.test_current_server_interval_seconds,
  testTimeoutMs: defaults.test_timeout_ms,
  serviceDeepProbeEnabled: defaults.service_probe_deep_enabled,
  serviceProbeBodyBytes: defaults.service_probe_body_bytes,
  serviceSuccessStatusCodes: defaults.service_success_status_codes,
  testConcurrency: defaults.test_concurrency,
  autoReconnectEnabled: defaults.auto_reconnect_enabled,
  reconnectCooldownSeconds: defaults.reconnect_cooldown_seconds,
  reconnectInstantOnFailedTest: defaults.reconnect_instant_on_failed_test,
  pingUrl: defaults.ping_url,
  localProxyPort: defaults.local_proxy_port,
  proxyExclusions: defaults.proxy_exclusions,
  systemProxyEnabled: defaults.system_proxy_enabled,
};

// Patch parsing must stay exact: no defaults added to untouched fields.
export const SettingsPatchSchema = SettingsSchema.partial().extend({
  testConcurrency: testConcurrency.optional(),
});
export type SettingsPatch = z.infer<typeof SettingsPatchSchema>;

export const ConnectionStateSchema = z.object({
  status: z.enum(["disconnected", "connecting", "connected", "reconnecting", "faulted"]),
  profileId: z.string().nullable(),
  proxyPort: z.number().int().nullable(),
});
export type ConnectionState = z.infer<typeof ConnectionStateSchema>;

export const RefreshResultSchema = z.object({
  added: z.number().int(),
  updated: z.number().int(),
  absent: z.number().int(),
  badLines: z.number().int(),
});
export type RefreshResult = z.infer<typeof RefreshResultSchema>;

export const ProbeServiceResultSchema = z.object({
  serviceProfileId: z.string(),
  reachable: z.boolean(),
  latencyMs: z.number().int().nullable().optional(),
  failureCode: z.string().nullable().optional(),
  message: z.string().nullable().optional(),
});

export const ProbeServerEventSchema = z.object({
  profileId: z.string(),
  status: z.enum(["testing", "done", "failed", "cancelled"]),
  latencyMs: z.number().int().nullable(),
  serviceResults: z.array(ProbeServiceResultSchema),
  // `current` probes patch only their own row; older events without the field
  // are mass-cycle events.
  scope: z.enum(["mass", "current"]).default("mass"),
});
export type ProbeServerEvent = z.infer<typeof ProbeServerEventSchema>;
/** Pre-parse shape: `scope` may be absent on older payloads and in tests. */
export type ProbeServerEventInput = z.input<typeof ProbeServerEventSchema>;

export const ProbeResultSchema = z.object({
  tested: z.number().int(),
  sorted: z.number().int(),
  finishedAt: timestamp,
  // Older payloads omit it; the native side always sends an explicit flag.
  cancelled: z.boolean().default(false),
});
export type ProbeResult = z.infer<typeof ProbeResultSchema>;

export const AntiDpiStatusSchema = z.object({
  status: z.literal("unsupported"),
});
export type AntiDpiStatus = z.infer<typeof AntiDpiStatusSchema>;

// Thin platform flag; desktop builds omit it in older tests, so default false.
export const PlatformInfoSchema = z.object({
  mobile: z.boolean().default(false),
});
export type PlatformInfo = z.infer<typeof PlatformInfoSchema>;

export const UpdateInfoSchema = z.object({
  version: z.string(),
  currentVersion: z.string(),
  notes: z.string().nullable(),
  pubDate: timestamp.nullable(),
  canInstallInApp: z.boolean(),
  releaseUrl: z.string(),
});
export type UpdateInfo = z.infer<typeof UpdateInfoSchema>;

export const UpdateProgressEventSchema = z.object({
  phase: z.enum(["downloading", "installing", "done"]),
  received: z.number().int().nonnegative(),
  total: z.number().int().nonnegative().nullable(),
});
export type UpdateProgressEvent = z.infer<typeof UpdateProgressEventSchema>;

export const EVENTS = {
  probeProgress: "probe-progress",
  probeServer: "probe-server",
  probeCancelled: "probe-cancelled",
  probeFinished: "probe-finished",
  connectionState: "connection-state",
  subscriptionRefreshed: "subscription-refreshed",
  updateProgress: "update-progress",
} as const;
