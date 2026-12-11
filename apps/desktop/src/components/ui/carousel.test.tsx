import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import {
  Carousel,
  CarouselContent,
  CarouselItem,
  CarouselNext,
  CarouselPrevious,
  type CarouselApi,
} from "./carousel";

type Api = {
  canScrollPrev: ReturnType<typeof vi.fn>;
  canScrollNext: ReturnType<typeof vi.fn>;
  scrollPrev: ReturnType<typeof vi.fn>;
  scrollNext: ReturnType<typeof vi.fn>;
  scrollTo: ReturnType<typeof vi.fn>;
  on: ReturnType<typeof vi.fn>;
  off: ReturnType<typeof vi.fn>;
};

/** jsdom has no layout, so a stub embla keeps the real one out of the way. */
const embla = vi.hoisted(() => ({ api: null as unknown }));

vi.mock("@animate-ui/react/primitives/carousel", () => ({
  default: () => [vi.fn(), embla.api],
}));

function createApi(): Api {
  const api = {
    canScrollPrev: vi.fn(() => true),
    canScrollNext: vi.fn(() => true),
    scrollPrev: vi.fn(),
    scrollNext: vi.fn(),
    scrollTo: vi.fn(),
    on: vi.fn(),
    off: vi.fn(),
  };
  // embla's `on`/`off` return the api for chaining.
  api.on.mockReturnValue(api);
  api.off.mockReturnValue(api);
  return api;
}

function renderCarousel(apiRef: (api: CarouselApi | undefined) => void) {
  return render(
    <Carousel aria-label="Rule slides" apiRef={apiRef}>
      <CarouselContent>
        {["DNS", "Direct", "Block"].map((label) => (
          <CarouselItem key={label}>{label}</CarouselItem>
        ))}
      </CarouselContent>
      <CarouselPrevious />
      <CarouselNext />
    </Carousel>,
  );
}

describe("carousel primitive", () => {
  let api: Api;

  beforeEach(() => {
    api = createApi();
    embla.api = api;
  });
  afterEach(cleanup);

  it("renders a labelled region with one slide per item", () => {
    renderCarousel(vi.fn());
    const region = screen.getByRole("region", { name: "Rule slides" });
    expect(region.getAttribute("data-slot")).toBe("carousel");
    expect(region.className).toContain("overflow-hidden");
    expect(screen.getByText("DNS").getAttribute("data-slot")).toBe(
      "carousel-item",
    );
    expect(document.querySelectorAll('[data-slot="carousel-item"]')).toHaveLength(
      3,
    );
  });

  it("renders slides before the embla api is ready", () => {
    embla.api = undefined;

    expect(() => renderCarousel(vi.fn())).not.toThrow();
    expect(screen.getByRole("region", { name: "Rule slides" })).toBeTruthy();
    expect(document.querySelectorAll('[data-slot="carousel-item"]')).toHaveLength(
      3,
    );
    expect(screen.queryByRole("button", { name: "Next slide" })).toBeNull();
  });

  it("publishes the embla api through apiRef", () => {
    const apiRef = vi.fn();
    const { unmount } = renderCarousel(apiRef);
    expect(apiRef).toHaveBeenCalledWith(api);
    expect(typeof apiRef.mock.calls.at(-1)?.[0]?.scrollTo).toBe("function");

    unmount();
    expect(apiRef).toHaveBeenLastCalledWith(undefined);
  });

  it("steps the embla api from the labelled previous/next buttons", () => {
    renderCarousel(vi.fn());

    fireEvent.click(screen.getByRole("button", { name: "Next slide" }));
    expect(api.scrollNext).toHaveBeenCalledTimes(1);

    fireEvent.click(screen.getByRole("button", { name: "Previous slide" }));
    expect(api.scrollPrev).toHaveBeenCalledTimes(1);
  });

  it("disables the arrows when embla reports the edge", () => {
    api.canScrollNext.mockReturnValue(false);
    renderCarousel(vi.fn());

    expect(
      (screen.getByRole("button", { name: "Next slide" }) as HTMLButtonElement)
        .disabled,
    ).toBe(true);
    expect(
      (
        screen.getByRole("button", {
          name: "Previous slide",
        }) as HTMLButtonElement
      ).disabled,
    ).toBe(false);
  });
});
