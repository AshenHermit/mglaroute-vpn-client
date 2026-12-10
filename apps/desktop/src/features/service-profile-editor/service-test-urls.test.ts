import { describe, expect, it } from "vitest";
import { draftToServiceTestUrl, serviceTestUrlToDraft } from "./service-test-urls";

describe("service test URL drafts", () => {
  it("strips disabled optional fields on save", () => {
    expect(
      draftToServiceTestUrl({
        url: "https://a.example",
        deepProbe: true,
        customBytes: false,
        bodyBytes: "4096",
        customSuccessCodes: false,
        successCodes: "301",
      }),
    ).toEqual({
      url: "https://a.example",
      deepProbe: true,
      customBytes: false,
      customSuccessCodes: false,
    });
  });

  it("round-trips rich stored entries into editable drafts", () => {
    const entry = {
      url: "https://a.example",
      deepProbe: false,
      customBytes: true,
      bodyBytes: 4096,
      customSuccessCodes: true,
      successCodes: "200,204",
    };
    expect(serviceTestUrlToDraft(entry)).toEqual({
      url: entry.url,
      deepProbe: false,
      customBytes: true,
      bodyBytes: "4096",
      customSuccessCodes: true,
      successCodes: "200,204",
    });
  });
});
