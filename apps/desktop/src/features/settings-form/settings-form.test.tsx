import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import "../../test-setup";

vi.mock("../../lib/invoke", () => ({ invoke: vi.fn() }));

import { invoke } from "../../lib/invoke";
import { SettingsForm } from "./SettingsForm";

const mockedInvoke = vi.mocked(invoke);

const settings = {
  autoRefetchEnabled: true,
  refetchIntervalMinutes: 60,
  autoTestEnabled: true,
  testIntervalMinutes: 10,
  testCurrentServerEnabled: false,
  testCurrentServerIntervalSeconds: 30,
  testTimeoutMs: 2000,
  serviceDeepProbeEnabled: true,
  serviceProbeBodyBytes: 32768,
  serviceSuccessStatusCodes: "",
  testConcurrency: 10,
  autoReconnectEnabled: false,
  reconnectCooldownSeconds: 30,
  pingUrl: "https://www.google.com/generate_204",
  localProxyPort: 10808,
  proxyExclusions: "localhost",
  systemProxyEnabled: true,
  reconnectInstantOnFailedTest: false,
};

describe("SettingsForm", () => {
  afterEach(() => cleanup());

  beforeEach(() => {
    vi.clearAllMocks();
    mockedInvoke.mockImplementation(async () => settings as never);
  });

  it("persists an auto-refetch toggle through settings_update", async () => {
    render(<SettingsForm />);

    const toggle = await screen.findByRole("switch", { name: /auto refetch/i });
    expect(toggle.getAttribute("aria-checked")).toBe("true");

    fireEvent.click(toggle);

    await waitFor(() =>
      expect(mockedInvoke).toHaveBeenCalledWith(
        "settings_update",
        { autoRefetchEnabled: false },
      ),
    );
  });

  it("edits and saves test concurrency through settings_update", async () => {
    render(<SettingsForm />);

    const input = await screen.findByRole("spinbutton", { name: /test concurrency/i });
    expect((input as HTMLInputElement).value).toBe("10");

    fireEvent.change(input, { target: { value: "12" } });
    fireEvent.click(screen.getByRole("button", { name: "Save settings" }));

    await waitFor(() =>
      expect(mockedInvoke).toHaveBeenCalledWith(
        "settings_update",
        expect.objectContaining({ testConcurrency: 12 }),
      ),
    );
  });

  it("constrains test concurrency to 1..20 inline", async () => {
    render(<SettingsForm />);
    const input = (await screen.findByRole("spinbutton", {
      name: /test concurrency/i,
    })) as HTMLInputElement;
    expect(input.min).toBe("1");
    expect(input.max).toBe("20");
  });

  it("persists instant failover toggle through settings_update", async () => {
    render(<SettingsForm />);

    const toggle = await screen.findByRole("switch", {
      name: /reconnect instantly on failed test/i,
    });
    expect(toggle.getAttribute("aria-checked")).toBe("false");
    // Label unchanged; description identifies flag as main recovery gate.
    expect(screen.getByText("Reconnect instantly on failed test")).toBeTruthy();
    expect(
      screen.getByText(
        "Main gate for repeated automatic recovery and failed-server switching. Disabled leaves a failed current server in place.",
      ),
    ).toBeTruthy();

    fireEvent.click(toggle);

    await waitFor(() =>
      expect(mockedInvoke).toHaveBeenCalledWith(
        "settings_update",
        { reconnectInstantOnFailedTest: true },
      ),
    );
  });

  it("gives the ping URL field a placeholder", async () => {
    render(<SettingsForm />);
    await screen.findByRole("switch", { name: /auto refetch/i });
    expect(
      (screen.getByRole("textbox", { name: /ping url/i }) as HTMLInputElement).placeholder,
    ).toBe("https://www.google.com/generate_204");
  });

  it("shows a unit or range placeholder on every numeric field", async () => {
    render(<SettingsForm />);
    await screen.findByRole("switch", { name: /auto refetch/i });
    const placeholders = [
      [/test interval/i, "e.g. 15 minutes"],
      [/test timeout/i, "e.g. 2000 ms"],
      [/test concurrency/i, "1-20"],
      [/reconnect cooldown/i, "e.g. 60 seconds"],
      [/local proxy port/i, "e.g. 1080"],
    ] as const;
    for (const [name, placeholder] of placeholders) {
      expect(
        (screen.getByRole("spinbutton", { name }) as HTMLInputElement).placeholder,
      ).toBe(placeholder);
    }
  });

  it("lets a numeric field stay empty and omits it when saving", async () => {
    render(<SettingsForm />);

    const input = (await screen.findByRole("spinbutton", {
      name: /test concurrency/i,
    })) as HTMLInputElement;
    fireEvent.change(input, { target: { value: "" } });
    expect(input.value).toBe("");

    fireEvent.click(screen.getByRole("button", { name: "Save settings" }));

    await waitFor(() => expect(mockedInvoke).toHaveBeenCalledTimes(2));
    const patch = mockedInvoke.mock.calls[1][1] as Record<string, unknown>;
    expect(patch).not.toHaveProperty("testConcurrency");
    expect(Object.keys(patch).length).toBeGreaterThan(0);
  });

  it("offers retry instead of hanging on settings load failure", async () => {
    mockedInvoke.mockRejectedValueOnce(new Error("boom"));
    render(<SettingsForm />);

    expect((await screen.findByRole("alert")).textContent).toContain(
      "Could not load settings. Try again once other operations finish.",
    );
    expect(screen.queryByText("Loading settings…")).toBeNull();

    fireEvent.click(screen.getByRole("button", { name: "Retry" }));

    expect(
      await screen.findByRole("switch", { name: /auto refetch/i }),
    ).toBeTruthy();
  });

  it("persists current-server test settings", async () => {
    render(<SettingsForm />);

    const toggle = await screen.findByRole("switch", { name: /test current server/i });
    expect(toggle.getAttribute("aria-checked")).toBe("false");
    const disabledInput = screen.getByRole("spinbutton", {
      name: /current server probe interval/i,
    }) as HTMLInputElement;
    expect(disabledInput.disabled).toBe(true);
    fireEvent.click(toggle);
    expect(disabledInput.disabled).toBe(false);
    await waitFor(() =>
      expect(mockedInvoke).toHaveBeenCalledWith(
        "settings_update",
        expect.objectContaining({ testCurrentServerEnabled: true }),
      ),
    );

    const input = screen.getByRole("spinbutton", {
      name: /current server probe interval/i,
    });
    expect((input as HTMLInputElement).value).toBe("30");
    fireEvent.change(input, { target: { value: "45" } });
    fireEvent.click(screen.getByRole("button", { name: "Save settings" }));
    await waitFor(() =>
      expect(mockedInvoke).toHaveBeenCalledWith(
        "settings_update",
        expect.objectContaining({ testCurrentServerIntervalSeconds: 45 }),
      ),
    );
  });

  it("keeps concurrent text edits on different fields", async () => {
    render(<SettingsForm />);
    const ping = (await screen.findByRole("textbox", {
      name: /ping url/i,
    })) as HTMLInputElement;
    const exclusions = screen.getByRole("textbox", {
      name: /proxy exclusions/i,
    }) as HTMLInputElement;

    fireEvent.change(ping, { target: { value: "https://ping.example/generate_204" } });
    fireEvent.change(exclusions, { target: { value: "localhost,127.0.0.1" } });
    fireEvent.click(screen.getByRole("button", { name: "Save settings" }));

    await waitFor(() =>
      expect(mockedInvoke).toHaveBeenCalledWith(
        "settings_update",
        expect.objectContaining({
          pingUrl: "https://ping.example/generate_204",
          proxyExclusions: "localhost,127.0.0.1",
        }),
      ),
    );
  });

  it("shows per-URL override hints on the default service probe fields", async () => {
    render(<SettingsForm />);
    expect(await screen.findByText(/Per-URL custom bytes override this/)).toBeTruthy();
    expect(screen.getByText(/Per-URL custom codes override this/)).toBeTruthy();
  });

  it("edits and saves service probe body bytes through settings_update", async () => {
    render(<SettingsForm />);

    const input = await screen.findByRole("spinbutton", { name: /service body bytes/i });
    expect((input as HTMLInputElement).value).toBe("32768");

    fireEvent.change(input, { target: { value: "4096" } });
    fireEvent.click(screen.getByRole("button", { name: "Save settings" }));

    await waitFor(() =>
      expect(mockedInvoke).toHaveBeenCalledWith(
        "settings_update",
        expect.objectContaining({ serviceProbeBodyBytes: 4096 }),
      ),
    );
  });

  it("edits and saves successful HTTP status codes through settings_update", async () => {
    render(<SettingsForm />);

    const input = await screen.findByRole("textbox", { name: /successful http status codes/i });
    expect((input as HTMLInputElement).value).toBe("");

    fireEvent.change(input, { target: { value: "200,204,301" } });
    fireEvent.click(screen.getByRole("button", { name: "Save settings" }));

    await waitFor(() =>
      expect(mockedInvoke).toHaveBeenCalledWith(
        "settings_update",
        expect.objectContaining({ serviceSuccessStatusCodes: "200,204,301" }),
      ),
    );
  });

  it("rolls back an optimistic toggle when persist fails", async () => {
    render(<SettingsForm />);
    const toggle = await screen.findByRole("switch", { name: /auto refetch/i });
    mockedInvoke.mockImplementationOnce(async (name, patch) => {
      expect(name).toBe("settings_update");
      expect(patch).toEqual({ autoRefetchEnabled: false });
      throw new Error("boom");
    });

    fireEvent.click(toggle);
    await waitFor(() => {
      expect(
        screen.getByRole("switch", { name: /auto refetch/i }).getAttribute("aria-checked"),
      ).toBe("true");
    });
    expect(mockedInvoke).toHaveBeenCalledWith(
      "settings_update",
      { autoRefetchEnabled: false },
    );
  });

  it("uses container queries for the settings fields", async () => {
    render(<SettingsForm />);
    const toggle = await screen.findByRole("switch", { name: /auto refetch/i });
    const row = toggle.closest('[data-slot="setting-row"]');
    expect(row?.className).toContain("@lg:grid-cols-2");
    expect(row?.className).not.toContain("sm:grid-cols-2");
    expect(row?.parentElement?.parentElement?.parentElement?.className).toContain(
      "@container",
    );
  });

  it("renders three setting groups with headings", async () => {
    render(<SettingsForm />);
    await screen.findByRole("switch", { name: /auto refetch/i });

    expect(
      screen.getByRole("heading", { name: "Subscriptions" }),
    ).toBeTruthy();
    expect(screen.getByRole("heading", { name: "Testing" })).toBeTruthy();
    expect(screen.getByRole("heading", { name: "Connection" })).toBeTruthy();
    expect(screen.getAllByText(/auto refetch enabled/i).length).toBe(1);
  });

  it("pairs each flag with its numeric input in one row", async () => {
    render(<SettingsForm />);
    const toggle = await screen.findByRole("switch", { name: /test current server/i });
    const input = screen.getByRole("spinbutton", {
      name: /current server probe interval/i,
    });

    const row = toggle.closest('[data-slot="setting-row"]');
    expect(row).toBeTruthy();
    expect(row?.contains(input)).toBe(true);
  });
});
