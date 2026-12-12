import { describe, it, expect } from "vitest";
import { SAFE_CODES } from "./errors";
import { ConnectionStateSchema } from "./schemas";

const SECRET = "SECRET-NONCE-9";

describe("reconnect recovery safe codes", () => {
  it("recovery allowed codes are all in SAFE_CODES, no new code added", () => {
    const allowed = [
      "connection_busy",
      "storage",
      "proxy",
      "core",
      "not_found",
      "invalid_input",
    ];
    for (const code of allowed) {
      expect(SAFE_CODES).toContain(code);
    }
    expect(SAFE_CODES.filter((c) => allowed.includes(c))).toHaveLength(6);
    for (const code of SAFE_CODES) {
      expect(code).not.toContain(SECRET);
      expect(code).not.toContain("://");
    }
  });

  it("reconnecting payload carries only status/profileId/proxyPort, no secrets or raw config", () => {
    const parsed = ConnectionStateSchema.parse({
      status: "reconnecting",
      profileId: "p-1",
      proxyPort: null,
    });
    expect(parsed.status).toBe("reconnecting");
    expect(Object.keys(parsed).sort()).toEqual(
      ["profileId", "proxyPort", "status"].sort(),
    );
    const serialized = JSON.stringify(parsed);
    expect(serialized).not.toContain(SECRET);
    expect(serialized).not.toContain("://");
    expect(serialized).not.toContain("config");
    expect(serialized).not.toContain("url");
    expect(serialized).not.toContain("token");
    // extra secret-bearing keys never survive schema parse
    const withExtra = ConnectionStateSchema.parse({
      status: "reconnecting",
      profileId: "p-1",
      proxyPort: null,
      url: `https://x/?t=${SECRET}`,
      rawConfig: SECRET,
    } as unknown as { status: string; profileId: string; proxyPort: null });
    expect(Object.keys(withExtra).sort()).toEqual(
      ["profileId", "proxyPort", "status"].sort(),
    );
    expect(JSON.stringify(withExtra)).not.toContain(SECRET);
  });
});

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
