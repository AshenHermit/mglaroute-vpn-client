import type { SettingsPatch } from "@mglaroute/contracts";

export const SERVICE_PROBE_FIELD_LABELS = {
  deepProbeEnabled: "Deep probe enabled",
  bodyBytes: "Default service body bytes",
  successCodes: "Default successful HTTP status codes",
} as const;

export function serviceProbeTogglePatch(checked: boolean): SettingsPatch {
  return { serviceDeepProbeEnabled: checked };
}
