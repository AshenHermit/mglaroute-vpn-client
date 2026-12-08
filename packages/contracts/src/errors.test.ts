import { describe, it, expect } from "vitest";
import { SAFE_CODES } from "./errors";

describe("SAFE_CODES drift", () => {
  it("should match all known CommandError variants from Rust", () => {
    const RUST_VARIANTS = [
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
      "vpn_interface_unavailable"
    ];
    
    for (const variant of RUST_VARIANTS) {
      expect(SAFE_CODES).toContain(variant);
    }
  });
});
