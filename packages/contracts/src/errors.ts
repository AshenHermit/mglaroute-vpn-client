export const SAFE_CODES = [
  "busy",
  "connection_busy",
  "probe_busy",
  "mutation_busy",
  "not_found",
  "invalid_input",
  "storage",
  "fetch",
  "core",
  "port_in_use",
  "proxy",
  "probe",
  "unsupported",
  "update_busy",
  "update",
  "vpn_permission_required",
  "vpn_interface_unavailable",
] as const;

export type CommandErrorCode = (typeof SAFE_CODES)[number];
