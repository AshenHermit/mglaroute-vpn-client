import "../../test-setup";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import type { ServiceProfile } from "@mglaroute/contracts";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

const setNoticeMock = vi.fn();
const setServiceProfilesMock = vi.fn(
  (value: ServiceProfile[] | ((current: ServiceProfile[]) => ServiceProfile[])) => {
    storeProfiles = typeof value === "function" ? value(storeProfiles) : value;
  },
);
let storeProfiles: ServiceProfile[] = [];
const fakeStore = {
  get serviceProfiles() {
    return storeProfiles;
  },
  setServiceProfiles: setServiceProfilesMock,
  setNotice: setNoticeMock,
};

vi.mock("../../lib/invoke", () => ({ invoke: vi.fn() }));
vi.mock("../../stores/app.store", () => ({
  useAppStore: (selector: (store: Record<string, unknown>) => unknown) =>
    selector(fakeStore),
}));

import { invoke } from "../../lib/invoke";
import { ServiceProfileEditor } from "./ServiceProfileEditor";

const mockedInvoke = vi.mocked(invoke);

const richProfile: ServiceProfile = {
  id: "svc-1",
  name: "Test",
  testUrls: [
    {
      url: "https://a.example",
      deepProbe: true,
      customBytes: true,
      bodyBytes: 4096,
      customSuccessCodes: true,
      successCodes: "200,204",
    },
  ],
  isEnabled: true,
  isDefault: false,
  createdAt: "2026-12-10T00:00:00Z",
  updatedAt: "2026-12-10T00:00:00Z",
};

describe("ServiceProfileEditor", () => {
  afterEach(() => {
    cleanup();
  });

  beforeEach(() => {
    vi.clearAllMocks();
    storeProfiles = [];
    mockedInvoke.mockResolvedValue([] as never);
  });

  it("opens add dialog and saves a rich profile", async () => {
    render(<ServiceProfileEditor />);
    fireEvent.click(screen.getByTestId("open-add-profile"));
    fireEvent.change(screen.getByTestId("profile-name"), { target: { value: "Test" } });
    fireEvent.change(screen.getByTestId("service-url-0"), {
      target: { value: "https://a.example" },
    });
    fireEvent.click(screen.getByTestId("save-service-profile"));
    await waitFor(() => {
      expect(mockedInvoke).toHaveBeenCalledWith("service_profile_create", {
        name: "Test",
        testUrls: [{
          url: "https://a.example",
          deepProbe: true,
          customBytes: false,
          customSuccessCodes: false,
        }],
      });
    });
  });

  it("prefills edit dialog with stored per-URL settings", async () => {
    mockedInvoke.mockImplementation(async (command) => {
      if (command === "service_profile_list") return [richProfile] as never;
      return [] as never;
    });
    storeProfiles = [richProfile];
    render(<ServiceProfileEditor />);
    await screen.findByText("Test");
    fireEvent.click(screen.getByTestId("edit-profile-svc-1"));
    expect((screen.getByTestId("service-url-0") as HTMLInputElement).value)
      .toBe("https://a.example");
    expect((screen.getByTestId("service-custom-codes-0") as HTMLInputElement).value)
      .toBe("200,204");
  });

  it("enable toggle patches only isEnabled", async () => {
    mockedInvoke.mockImplementation(async (command) => {
      if (command === "service_profile_list") return [richProfile] as never;
      return [] as never;
    });
    storeProfiles = [richProfile];
    render(<ServiceProfileEditor />);
    fireEvent.click(await screen.findByRole("switch", { name: "Enable Test" }));
    await waitFor(() => {
      expect(mockedInvoke).toHaveBeenCalledWith("service_profile_update", {
        id: "svc-1",
        isEnabled: false,
      });
    });
  });

  it("shows generic notice when save fails", async () => {
    mockedInvoke.mockImplementation(async (command) => {
      if (command === "service_profile_create") {
        throw new Error("sqlite os error: native failure");
      }
      return [] as never;
    });
    render(<ServiceProfileEditor />);
    fireEvent.click(screen.getByTestId("open-add-profile"));
    fireEvent.change(screen.getByTestId("profile-name"), { target: { value: "Test" } });
    fireEvent.change(screen.getByTestId("service-url-0"), {
      target: { value: "https://a.example" },
    });
    fireEvent.click(screen.getByTestId("save-service-profile"));
    await waitFor(() => {
      expect(setNoticeMock).toHaveBeenCalledWith("Could not add service profile", "error");
    });
    expect(screen.queryByText(/native|sqlite|os error/i)).toBeNull();
  });

  it("disables Cancel while save is in flight", async () => {
    let resolveSave!: (value: ServiceProfile) => void;
    mockedInvoke.mockImplementation((command) => {
      if (command === "service_profile_create") {
        return new Promise<ServiceProfile>((resolve) => {
          resolveSave = resolve;
        });
      }
      return Promise.resolve([] as never);
    });
    render(<ServiceProfileEditor />);
    fireEvent.click(screen.getByTestId("open-add-profile"));
    fireEvent.change(screen.getByTestId("profile-name"), { target: { value: "Test" } });
    fireEvent.change(screen.getByTestId("service-url-0"), {
      target: { value: "https://a.example" },
    });
    fireEvent.click(screen.getByTestId("save-service-profile"));
    const cancel = screen.getByRole("button", { name: "Cancel" });
    await waitFor(() => expect(cancel.hasAttribute("disabled")).toBe(true));
    expect(screen.getByTestId("save-service-profile").hasAttribute("disabled")).toBe(true);
    resolveSave(richProfile);
    await waitFor(() => expect(screen.queryByRole("button", { name: "Cancel" })).toBeNull());
  });

  it("uses a functional store update so concurrent rows are not dropped", async () => {
    storeProfiles = [richProfile];
    let resolveToggle!: (value: ServiceProfile) => void;
    const afterToggle: ServiceProfile[] = [
      { ...richProfile, isEnabled: false },
      { ...richProfile, id: "svc-2", name: "Second" },
    ];
    mockedInvoke.mockImplementation((command) => {
      if (command === "service_profile_update") {
        return new Promise<ServiceProfile>((resolve) => {
          resolveToggle = resolve;
        });
      }
      if (command === "service_profile_list") return Promise.resolve(afterToggle as never);
      return Promise.resolve([] as never);
    });
    render(<ServiceProfileEditor />);
    fireEvent.click(await screen.findByRole("switch", { name: "Enable Test" }));
    await waitFor(() => expect(resolveToggle).toBeDefined());
    // Simulate an unrelated store update arriving while the command is pending.
    storeProfiles = [
      ...storeProfiles,
      { ...richProfile, id: "svc-2", name: "Second" },
    ];
    resolveToggle({ ...richProfile, isEnabled: false });
    await waitFor(() => {
      expect(storeProfiles).toHaveLength(2);
      expect(storeProfiles[0]?.isEnabled).toBe(false);
      expect(storeProfiles[1]?.id).toBe("svc-2");
    });
  });
});
