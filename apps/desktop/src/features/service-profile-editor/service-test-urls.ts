import type { ServiceTestUrl } from "@mglaroute/contracts";

export type ServiceTestUrlDraft = {
  url: string;
  deepProbe: boolean;
  customBytes: boolean;
  bodyBytes: string;
  customSuccessCodes: boolean;
  successCodes: string;
};

const MAX_BODY_BYTES = 1_048_576;

export function makeServiceTestUrlDraft(): ServiceTestUrlDraft {
  return {
    url: "",
    deepProbe: true,
    customBytes: false,
    bodyBytes: "",
    customSuccessCodes: false,
    successCodes: "",
  };
}

export function serviceTestUrlToDraft(entry: ServiceTestUrl): ServiceTestUrlDraft {
  return {
    url: entry.url,
    deepProbe: entry.deepProbe,
    customBytes: entry.customBytes,
    bodyBytes: entry.bodyBytes === undefined ? "" : String(entry.bodyBytes),
    customSuccessCodes: entry.customSuccessCodes,
    successCodes: entry.successCodes ?? "",
  };
}

export function draftToServiceTestUrl(draft: ServiceTestUrlDraft): ServiceTestUrl {
  const result: ServiceTestUrl = {
    url: draft.url.trim(),
    deepProbe: draft.deepProbe,
    customBytes: draft.customBytes,
    customSuccessCodes: draft.customSuccessCodes,
  };
  if (draft.customBytes) {
    const parsed = Number.parseInt(draft.bodyBytes, 10);
    const clamped = Number.isFinite(parsed)
      ? Math.min(MAX_BODY_BYTES, Math.max(0, parsed))
      : 0;
    result.bodyBytes = clamped;
  }
  if (draft.customSuccessCodes) {
    result.successCodes = draft.successCodes.trim();
  }
  return result;
}
