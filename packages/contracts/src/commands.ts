import { z } from "zod";
import {
  AntiDpiStatusSchema,
  ConnectionStateSchema,
  FeedServiceListSchema,
  PlatformInfoSchema,
  ProbeResultSchema,
  ProfileSchema,
  RefreshResultSchema,
  RoutingProfileSchema,
  RoutingRuleSchema,
  ServiceProfileSchema,
  ServiceTestUrlsSchema,
  SettingsPatchSchema,
  SettingsSchema,
  ServerTagSchema,
  SubscriptionSchema,
  UpdateInfoSchema,
} from "./schemas";

export const EmptyArgsSchema = z.object({});
export type EmptyArgs = z.infer<typeof EmptyArgsSchema>;

const IdArgsSchema = z.object({ id: z.string() });
const RoutingProfileActivateArgsSchema = IdArgsSchema.extend({
  activate: z.boolean().optional(),
});

const SubscriptionAddArgsSchema = z.object({
  url: z.string(),
  name: z.string().optional(),
});

const SubscriptionUpdateArgsSchema = z.object({
  id: z.string(),
  name: z.string().optional(),
  url: z.string().optional(),
  enabled: z.boolean().optional(),
  autoRefetchMinutes: z.number().int().optional(),
});

const ServiceProfileCreateArgsSchema = z.object({
  name: z.string(),
  testUrls: ServiceTestUrlsSchema,
});

const ServiceProfileUpdateArgsSchema = z.object({
  id: z.string(),
  name: z.string().optional(),
  testUrls: ServiceTestUrlsSchema.optional(),
  isEnabled: z.boolean().optional(),
  isDefault: z.boolean().optional(),
});

const ConnectionConnectArgsSchema = z.object({
  profileId: z.string().nullish(),
});

const CatchAllOutboundSchema = z.enum(["proxy", "direct"]);

const RoutingProfileCreateArgsSchema = z.object({
  name: z.string(),
  catchAllOutbound: CatchAllOutboundSchema.optional(),
});

const RoutingProfileUpdateArgsSchema = z.object({
  id: z.string(),
  name: z.string(),
  catchAllOutbound: CatchAllOutboundSchema.optional(),
});

const RoutingRuleListArgsSchema = z.object({ profileId: z.string() });

const RoutingRuleCreateArgsSchema = z.object({
  profileId: z.string().nullable().optional(),
  remark: z.string(),
  enabled: z.boolean(),
  outbound: z.string(),
  domains: z.array(z.string()),
  ips: z.array(z.string()),
});

const RoutingRuleUpdateArgsSchema = z.object({
  id: z.string(),
  remark: z.string(),
  enabled: z.boolean(),
  outbound: z.string(),
  domains: z.array(z.string()),
  ips: z.array(z.string()),
});

const RoutingRuleReorderArgsSchema = z.object({
  id: z.string(),
  direction: z.union([z.literal(-1), z.literal(1)]),
});

const ServerTagArgsSchema = z.object({
  id: z.string(),
  tag: ServerTagSchema,
});

const ServerTagsSetArgsSchema = z.object({
  id: z.string(),
  tags: z.array(ServerTagSchema).max(20),
});

const ServerBlacklistSetArgsSchema = z.object({
  id: z.string(),
  blacklisted: z.boolean(),
});

const UpdateOpenReleasesArgsSchema = z.object({ url: z.string() });

const OkSchema = z.null();

export const COMMANDS = {
  app_version: { args: EmptyArgsSchema, response: z.string() },
  subscription_add: { args: SubscriptionAddArgsSchema, response: SubscriptionSchema },
  subscription_list: { args: EmptyArgsSchema, response: z.array(SubscriptionSchema) },
  subscription_update: { args: SubscriptionUpdateArgsSchema, response: SubscriptionSchema },
  subscription_remove: { args: IdArgsSchema, response: OkSchema },
  subscription_refresh: { args: IdArgsSchema, response: RefreshResultSchema },
  service_profile_list: { args: EmptyArgsSchema, response: z.array(ServiceProfileSchema) },
  service_profile_create: { args: ServiceProfileCreateArgsSchema, response: ServiceProfileSchema },
  service_profile_update: { args: ServiceProfileUpdateArgsSchema, response: ServiceProfileSchema },
  service_profile_remove: { args: IdArgsSchema, response: OkSchema },
  settings_get: { args: EmptyArgsSchema, response: SettingsSchema },
  settings_update: { args: SettingsPatchSchema, response: SettingsSchema },
  probe_run: { args: EmptyArgsSchema, response: ProbeResultSchema },
  probe_cancel: { args: EmptyArgsSchema, response: z.boolean() },
  profile_list: { args: EmptyArgsSchema, response: z.array(ProfileSchema) },
  server_tag_add: { args: ServerTagArgsSchema, response: ProfileSchema },
  server_tag_remove: { args: ServerTagArgsSchema, response: ProfileSchema },
  server_tags_set: { args: ServerTagsSetArgsSchema, response: ProfileSchema },
  server_blacklist_set: { args: ServerBlacklistSetArgsSchema, response: ProfileSchema },
  server_tags_list: { args: EmptyArgsSchema, response: z.array(ServerTagSchema) },
  routing_profile_list: { args: EmptyArgsSchema, response: z.array(RoutingProfileSchema) },
  routing_profile_create: { args: RoutingProfileCreateArgsSchema, response: RoutingProfileSchema },
  routing_profile_update: { args: RoutingProfileUpdateArgsSchema, response: RoutingProfileSchema },
  routing_profile_activate: { args: RoutingProfileActivateArgsSchema, response: RoutingProfileSchema },
  routing_profile_remove: { args: IdArgsSchema, response: OkSchema },
  routing_rule_list: { args: RoutingRuleListArgsSchema, response: z.array(RoutingRuleSchema) },
  routing_rule_create: { args: RoutingRuleCreateArgsSchema, response: RoutingRuleSchema },
  routing_rule_update: { args: RoutingRuleUpdateArgsSchema, response: RoutingRuleSchema },
  routing_rule_remove: { args: IdArgsSchema, response: OkSchema },
  routing_rule_reorder: { args: RoutingRuleReorderArgsSchema, response: OkSchema },
  connection_status: { args: EmptyArgsSchema, response: ConnectionStateSchema },
  connection_connect: { args: ConnectionConnectArgsSchema, response: ConnectionStateSchema },
  connection_disconnect: { args: EmptyArgsSchema, response: ConnectionStateSchema },
  feed_services: { args: EmptyArgsSchema, response: FeedServiceListSchema },
  platform_info: { args: EmptyArgsSchema, response: PlatformInfoSchema },
  anti_dpi_status: { args: EmptyArgsSchema, response: AntiDpiStatusSchema },
  anti_dpi_start: { args: EmptyArgsSchema, response: AntiDpiStatusSchema },
  anti_dpi_stop: { args: EmptyArgsSchema, response: AntiDpiStatusSchema },
  update_check: { args: EmptyArgsSchema, response: UpdateInfoSchema.nullable() },
  update_install: { args: EmptyArgsSchema, response: OkSchema },
  update_open_releases: { args: UpdateOpenReleasesArgsSchema, response: OkSchema },
} as const;

export type CommandName = keyof typeof COMMANDS;
export type CommandArgs<K extends CommandName> = z.infer<(typeof COMMANDS)[K]["args"]>;
export type CommandResponse<K extends CommandName> = z.infer<(typeof COMMANDS)[K]["response"]>;
