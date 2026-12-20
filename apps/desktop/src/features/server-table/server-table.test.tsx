import { cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { Profile } from "@mglaroute/contracts";
import { ServerTable } from "./ServerTable";

function profile(
  id: string,
  latencyMs: number | null,
  reachable: boolean,
  sortIndex: number,
  checkedAt?: string,
): Profile {
  return {
    id,
    subscriptionId: "sub-1",
    serverId: id,
    link: "vless://secret@node.example.com:443",
    remarks: id,
    protocol: "vless",
    address: "node.example.com",
    port: 443,
    rawConfig: "{}",
    present: true,
    tags: [],
    blacklisted: false,
    latencyMs,
    reachable,
    checkedAt: checkedAt ?? null,
    sortIndex,
    createdAt: "2026-11-24T00:00:00Z",
    updatedAt: "2026-11-24T00:00:00Z",
  };
}

describe("ServerTable", () => {
  afterEach(cleanup);

  it("marks rows pending in the current run as not tested yet while a test runs", () => {
    const profiles = [
      profile("p-previously-ok", 10, true, 0, "2026-12-08T00:00:00Z"),
      profile("p-stale-fail", 5, false, 1),
      profile("p-untested", null, false, 2),
      profile("p-previously-failed", null, false, 3, "2026-12-08T00:00:00Z"),
    ];
    const { rerender, unmount } = render(
      <ServerTable
        profiles={profiles}
        probeRunning
        testingIds={["p-stale-fail"]}
        resultIds={[]}
      />,
    );

    const byId = new Map(
      screen
        .getAllByTestId("server-row")
        .map((row) => [row.getAttribute("data-profile-id"), row]),
    );
    // Prior ok (positive latency + checkedAt) is pending in this run, but its
    // availability and measured delay stay visible.
    expect(byId.get("p-previously-ok")?.textContent).toContain("not tested yet");
    expect(byId.get("p-previously-ok")?.textContent).toContain("10 ms");
    expect(byId.get("p-stale-fail")?.textContent).toContain("Testing...");
    expect(byId.get("p-stale-fail")?.textContent).not.toContain("not tested yet");
    expect(byId.get("p-untested")?.textContent).toContain("not tested yet");
    expect(byId.get("p-previously-failed")?.textContent).toContain("not tested yet");

    // Terminal events for this run: rows show their new result.
    rerender(
      <ServerTable
        profiles={profiles}
        probeRunning
        testingIds={[]}
        resultIds={["p-previously-ok", "p-stale-fail", "p-previously-failed"]}
      />,
    );
    expect(byId.get("p-previously-ok")?.textContent).not.toContain("not tested yet");
    expect(byId.get("p-previously-ok")?.textContent).toContain("ok");
    expect(byId.get("p-stale-fail")?.textContent).not.toContain("Testing...");
    expect(byId.get("p-stale-fail")?.textContent).toContain("failed");
    expect(byId.get("p-untested")?.textContent).toContain("not tested yet");

    // Run settled: placeholder disappears, persisted results return.
    rerender(<ServerTable profiles={profiles} probeRunning={false} resultIds={[]} />);
    expect(byId.get("p-untested")?.textContent).not.toContain("not tested yet");
    expect(byId.get("p-untested")?.textContent).toContain("failed");
    expect(byId.get("p-previously-failed")?.textContent).toContain("failed");
    unmount();
  });

  it("sorts passing median 34 before median 817 and pushes failed servers last", () => {
    render(
      <ServerTable
        profiles={[
          profile("p-slow", 817, true, 0),
          profile("p-failed", 0, false, 1),
          profile("p-fast", 34, true, 2),
          profile("p-mid", 300, true, 3),
        ]}
      />,
    );

    const rows = screen.getAllByTestId("server-row");
    expect(rows.map((row) => row.getAttribute("data-profile-id"))).toEqual([
      "p-fast",
      "p-mid",
      "p-slow",
      "p-failed",
    ]);
    expect(rows[0].textContent).toContain("34 ms");
    expect(rows[1].textContent).toContain("300 ms");
    expect(rows[2].textContent).toContain("817 ms");
    expect(rows[3].textContent).toContain("failed");
    expect(rows[3].className).toContain("opacity-60");
  });

  it("keeps long server names single-line with a title inside a scrollable table area", () => {
    const name = "us United States | TG:@HardVpn_robot_bot_t.me/jsxrd";
    const item = { ...profile("p-1", 10, true, 0), remarks: name };
    const { container } = render(<ServerTable profiles={[item]} />);

    expect(container.querySelector("table")?.className).toContain("table-fixed");

    const cell = screen.getByText(name).closest("td")!;
    expect(cell.className).toContain("truncate");
    expect(cell.getAttribute("title")).toBe(name);

    const headerRow = screen.getByText("Server").closest("tr")!;
    for (const heading of headerRow.querySelectorAll("th")) {
      expect(heading.className).toContain("whitespace-nowrap");
    }
  });

  it("row body click does not select a server", () => {
    const onSelect = vi.fn();
    render(<ServerTable profiles={[profile("p-1", 10, true, 0)]} onSelect={onSelect} />);
    fireEvent.click(screen.getByTestId("server-row"));
    expect(onSelect).not.toHaveBeenCalled();
  });

  it("power button sets the active server", () => {
    const onSelect = vi.fn();
    render(
      <ServerTable
        profiles={[profile("p-1", 10, true, 0), profile("p-2", 20, true, 1)]}
        selectedId="p-1"
        onSelect={onSelect}
      />,
    );
    const buttons = screen.getAllByTestId("server-power");
    const p2 = buttons.find((b) => b.getAttribute("data-profile-id") === "p-2");
    fireEvent.click(p2!);
    expect(onSelect).toHaveBeenCalledWith("p-2");
  });

  it("renders three power states", () => {
    const { rerender } = render(
      <ServerTable profiles={[profile("p-1", 10, true, 0)]} selectedId={null} />,
    );
    expect(screen.getByTestId("server-power").getAttribute("data-state")).toBe("inactive");

    rerender(<ServerTable profiles={[profile("p-1", 10, true, 0)]} selectedId="p-1" />);
    expect(screen.getByTestId("server-power").getAttribute("data-state")).toBe("active");

    rerender(
      <ServerTable profiles={[profile("p-1", 10, true, 0)]} selectedId="p-1" connectedId="p-1" />,
    );
    expect(screen.getByTestId("server-power").getAttribute("data-state")).toBe("connected");
  });

  it("does not render a per-row favorite button and marks favorites inline", () => {
    render(
      <ServerTable
        profiles={[profile("p-1", 10, true, 0)]}
        favorites={["p-1"]}
        onToggleFavorite={vi.fn()}
      />,
    );
    expect(screen.queryByTestId("server-favorite")).toBeNull();
    expect(screen.getByTestId("server-favorite-marker")).toBeTruthy();
  });

  it("renders tag chips and a blacklisted badge", () => {
    const tagged = {
      ...profile("p-1", 10, true, 0),
      tags: ["work", "vip"],
      blacklisted: true,
    };
    render(<ServerTable profiles={[tagged]} />);
    const row = screen.getAllByTestId("server-row")[0];
    const chips = within(row)
      .getAllByTestId("server-tag-chip")
      .map((chip) => chip.textContent);
    expect(chips).toContain("work");
    expect(chips).toContain("vip");
    expect(within(row).getByTestId("server-blacklisted-badge").textContent).toBe(
      "Blacklisted",
    );
  });

  it("renders the rows in their own scroll region", () => {
    render(<ServerTable profiles={[profile("p-1", 10, true, 0)]} />);
    const region = screen.getByTestId("server-rows");
    expect(region.className.split(" ")).toContain("overflow-y-auto");
    expect(region.querySelector("table")).toBeTruthy();
    expect(screen.getByText("Delay").closest("thead")?.className).toContain("sticky");
  });

  it("opens details with the clicked profile", () => {    const onOpenDetails = vi.fn();
    const item = profile("p-1", 10, true, 0);
    render(<ServerTable profiles={[item]} onOpenDetails={onOpenDetails} />);

    const details = screen.getByTestId("server-details");
    expect(details.getAttribute("aria-label")).toBe("Server details: p-1");
    fireEvent.click(details);
    expect(onOpenDetails).toHaveBeenCalledWith(item);
  });

  it("hides Protocol, Address and State below the 640px container but keeps a single table", () => {
    const { container } = render(<ServerTable profiles={[profile("p-1", 10, true, 0)]} />);

    expect(container.querySelectorAll("table")).toHaveLength(1);
    const hiddenBelowContainer = (className: string) => {
      const tokens = className.split(" ");
      return tokens.includes("hidden") && tokens.includes("@min-[640px]:table-cell");
    };
    for (const heading of ["Protocol", "Address", "State"]) {
      expect(hiddenBelowContainer(screen.getByText(heading).className)).toBe(true);
    }
    expect(hiddenBelowContainer(screen.getByText("vless").className)).toBe(true);
    expect(hiddenBelowContainer(screen.getByText("node.example.com").className)).toBe(true);
    for (const always of ["Server", "Delay"]) {
      expect(hiddenBelowContainer(screen.getByText(always).className)).toBe(false);
    }
  });
});
