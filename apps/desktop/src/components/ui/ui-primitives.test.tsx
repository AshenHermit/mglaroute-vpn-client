import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import {
  Collapsible,
  CollapsiblePanel,
  CollapsibleTrigger,
} from "./collapsible";
import { Switch } from "./switch";
import { Tabs, TabsContent, TabsList, TabsTrigger } from "./tabs";

describe("animated ui primitives", () => {
  afterEach(cleanup);

  it("switch_renders_radix_root_and_thumb", () => {
    render(<Switch checked={false} onCheckedChange={vi.fn()} label="Active" />);

    const root = screen.getByRole("switch", { name: "Active" });
    expect(root.getAttribute("data-slot")).toBe("switch");
    expect(root.querySelector('[data-slot="switch-thumb"]')).not.toBeNull();
  });

  it("tabs_renders_indicator", () => {
    render(
      <Tabs defaultValue="one">
        <TabsList>
          <TabsTrigger value="one">One</TabsTrigger>
          <TabsTrigger value="two">Two</TabsTrigger>
        </TabsList>
        <TabsContent value="one">First panel</TabsContent>
        <TabsContent value="two">Second panel</TabsContent>
      </Tabs>,
    );

    const list = screen.getByRole("tablist");
    const indicator = list.querySelector('[data-slot="tabs-indicator"]');
    expect(indicator).not.toBeNull();
    expect(indicator?.getAttribute("data-state")).toBe("active");

    const second = screen.getByRole("tab", { name: "Two" });
    fireEvent.mouseDown(second, { button: 0 });
    fireEvent.click(second);

    const moved = list.querySelector('[data-slot="tabs-indicator"]');
    expect(moved).not.toBeNull();
    expect(moved?.getAttribute("data-state")).toBe("active");
    expect(screen.getByRole("tab", { name: "Two" }).getAttribute("aria-selected")).toBe(
      "true",
    );
  });

  it("collapsible_toggles_panel", () => {
    render(
      <Collapsible>
        <CollapsibleTrigger>Details</CollapsibleTrigger>
        <CollapsiblePanel>Hidden body</CollapsiblePanel>
      </Collapsible>,
    );

    expect(screen.queryByText("Hidden body")).toBeNull();
    expect(screen.getByRole("button", { name: "Details" }).getAttribute("data-state")).toBe(
      "closed",
    );

    fireEvent.click(screen.getByRole("button", { name: "Details" }));

    expect(screen.getByText("Hidden body")).toBeTruthy();
    expect(screen.getByRole("button", { name: "Details" }).getAttribute("data-state")).toBe(
      "open",
    );
  });
});
