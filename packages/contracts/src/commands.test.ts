import { describe, expect, it } from "vitest";
import { COMMANDS } from "./commands";

const EXPECTED_COMMAND_NAMES = [
  "anti_dpi_start",
  "anti_dpi_status",
  "anti_dpi_stop",
  "app_version",
  "connection_connect",
  "connection_disconnect",
  "connection_status",
  "feed_services",
  "platform_info",
  "probe_cancel",
  "probe_run",
  "profile_list",
  "routing_profile_activate",
  "routing_profile_create",
  "routing_profile_list",
  "routing_profile_remove",
  "routing_profile_update",
  "routing_rule_create",
  "routing_rule_list",
  "routing_rule_remove",
  "routing_rule_reorder",
  "routing_rule_update",
  "service_profile_create",
  "service_profile_list",
  "service_profile_remove",
  "service_profile_update",
  "settings_get",
  "settings_update",
  "subscription_add",
  "subscription_list",
  "subscription_refresh",
  "subscription_remove",
  "subscription_update",
  "update_check",
  "update_install",
  "update_open_releases",
] as const;

describe("COMMANDS", () => {
  it("matches the Rust command surface", () => {
    expect(Object.keys(COMMANDS).sort()).toEqual([...EXPECTED_COMMAND_NAMES].sort());
  });

  it("uses an empty args schema for no-argument commands", () => {
    expect(COMMANDS.settings_get.args.parse({})).toEqual({});
    expect(COMMANDS.update_check.args.parse({})).toEqual({});
  });

  it("accepts routing_profile_update args without enabled", () => {
    expect(COMMANDS.routing_profile_update.args.parse({ id: "rp-1", name: "Renamed" })).toEqual({
      id: "rp-1",
      name: "Renamed",
    });
  });

  it("accepts routing_profile_activate with an optional deactivate flag", () => {
    expect(COMMANDS.routing_profile_activate.args.parse({ id: "rp-1" })).toEqual({
      id: "rp-1",
    });
    expect(
      COMMANDS.routing_profile_activate.args.parse({ id: "rp-1", activate: false }),
    ).toEqual({ id: "rp-1", activate: false });
  });
});
