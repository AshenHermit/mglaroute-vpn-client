import { describe, expect, it } from "vitest";
import { SERVICE_PROBE_FIELD_LABELS, serviceProbeTogglePatch } from "./service-probe-fields";

describe("service probe settings fields", () => {
  it("uses default-oriented labels", () => {
    expect(SERVICE_PROBE_FIELD_LABELS).toEqual({
      deepProbeEnabled: "Deep probe enabled",
      bodyBytes: "Default service body bytes",
      successCodes: "Default successful HTTP status codes",
    });
  });

  it("patches only the global deep-probe flag", () => {
    expect(serviceProbeTogglePatch(false)).toEqual({ serviceDeepProbeEnabled: false });
  });
});
