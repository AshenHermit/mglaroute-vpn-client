import useEmblaCarousel from "@animate-ui/react/primitives/carousel";
import type {
  CarouselOptions,
  EmblaViewportRefType,
} from "@animate-ui/react/primitives/carousel";
import { ChevronLeft, ChevronRight } from "lucide-react";
import * as React from "react";
import { cn } from "../../lib/utils";

export type { CarouselOptions };
/** The Embla instance, once mounted; call `scrollTo(index)` to jump. */
export type CarouselApi = NonNullable<
  ReturnType<typeof useEmblaCarousel>[1]
>;

type CarouselContextValue = {
  carouselRef: EmblaViewportRefType;
  api: CarouselApi | undefined;
  canScrollPrev: boolean;
  canScrollNext: boolean;
};

const CarouselContext = React.createContext<CarouselContextValue | null>(null);

function useCarousel(): CarouselContextValue {
  const context = React.useContext(CarouselContext);
  if (!context) {
    throw new Error("useCarousel must be used within a <Carousel />");
  }
  return context;
}

export type CarouselProps = Omit<
  React.ComponentProps<"div">,
  "aria-roledescription"
> & {
  /** Animate UI `scale`/`visible` sizing plus Embla options. */
  opts?: CarouselOptions;
  /** Receives the Embla instance once mounted, and `undefined` on teardown. */
  apiRef?: (api: CarouselApi | undefined) => void;
};

/**
 * shadcn-style carousel on the Animate UI animated Embla hook. The root is the
 * accessible region and the horizontal scroll container, so slides never widen
 * the page.
 */
export function Carousel({
  opts,
  apiRef,
  className,
  children,
  ...props
}: CarouselProps) {
  const [carouselRef, emblaApi] = useEmblaCarousel(opts);
  const [canScrollPrev, setCanScrollPrev] = React.useState(false);
  const [canScrollNext, setCanScrollNext] = React.useState(false);

  React.useEffect(() => {
    apiRef?.(emblaApi);
    return () => apiRef?.(undefined);
  }, [emblaApi, apiRef]);

  React.useEffect(() => {
    if (!emblaApi) return;
    const api = emblaApi;
    const update = () => {
      setCanScrollPrev(api.canScrollPrev());
      setCanScrollNext(api.canScrollNext());
    };
    update();
    api.on("select", update).on("reInit", update).on("resize", update);
    return () => {
      api.off("select", update).off("reInit", update).off("resize", update);
    };
  }, [emblaApi]);

  // Context is always present; the arrows hide themselves until Embla mounts.
  const contextValue = React.useMemo<CarouselContextValue>(
    () => ({ carouselRef, api: emblaApi, canScrollPrev, canScrollNext }),
    [carouselRef, emblaApi, canScrollPrev, canScrollNext],
  );

  return (
    <CarouselContext.Provider value={contextValue}>
      <div
        role="region"
        aria-roledescription="carousel"
        data-slot="carousel"
        className={cn("relative overflow-hidden", className)}
        {...props}
      >
        {children}
      </div>
    </CarouselContext.Provider>
  );
}

export function CarouselContent({
  className,
  ...props
}: React.ComponentProps<"div">) {
  const { carouselRef } = useCarousel();
  return (
    <div
      ref={carouselRef}
      data-slot="carousel-viewport"
      className="overflow-hidden"
    >
      <div
        data-slot="carousel-content"
        className={cn("flex", className)}
        {...props}
      />
    </div>
  );
}

export function CarouselItem({
  className,
  ...props
}: React.ComponentProps<"div">) {
  return (
    <div
      role="group"
      aria-roledescription="slide"
      data-slot="carousel-item"
      className={cn("min-w-0 shrink-0 grow-0 basis-full", className)}
      {...props}
    />
  );
}

const arrowClassName =
  "inline-flex size-11 items-center justify-center rounded-full border border-border bg-background/90 text-foreground disabled:cursor-not-allowed disabled:opacity-50 focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-offset-2 focus-visible:ring-offset-background";

export function CarouselPrevious({
  className,
  label = "Previous slide",
  ...props
}: React.ComponentProps<"button"> & { label?: string }) {
  const { api, canScrollPrev } = useCarousel();
  if (!api) return null;
  return (
    <button
      type="button"
      aria-label={label}
      data-slot="carousel-previous"
      disabled={!canScrollPrev}
      onClick={() => api.scrollPrev()}
      className={cn(
        arrowClassName,
        "absolute top-1/2 left-2 -translate-y-1/2",
        className,
      )}
      {...props}
    >
      <ChevronLeft aria-hidden className="size-4" />
    </button>
  );
}

export function CarouselNext({
  className,
  label = "Next slide",
  ...props
}: React.ComponentProps<"button"> & { label?: string }) {
  const { api, canScrollNext } = useCarousel();
  if (!api) return null;
  return (
    <button
      type="button"
      aria-label={label}
      data-slot="carousel-next"
      disabled={!canScrollNext}
      onClick={() => api.scrollNext()}
      className={cn(
        arrowClassName,
        "absolute top-1/2 right-2 -translate-y-1/2",
        className,
      )}
      {...props}
    >
      <ChevronRight aria-hidden className="size-4" />
    </button>
  );
}
