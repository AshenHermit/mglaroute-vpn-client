import { Collapsible as CollapsiblePrimitive } from "@animate-ui/react/primitives/radix-ui";
import type { ComponentProps } from "react";
import { cn } from "../../lib/utils";

export type CollapsibleProps = ComponentProps<typeof CollapsiblePrimitive.Root>;
export type CollapsibleTriggerProps = ComponentProps<typeof CollapsiblePrimitive.Trigger>;
export type CollapsiblePanelProps = ComponentProps<typeof CollapsiblePrimitive.Content>;

/** Animated collapsible built on the Animate UI Radix Collapsible primitive. */
export function Collapsible(props: CollapsibleProps) {
  return <CollapsiblePrimitive.Root data-slot="collapsible" {...props} />;
}

export function CollapsibleTrigger({ className, ...props }: CollapsibleTriggerProps) {
  return (
    <CollapsiblePrimitive.Trigger
      data-slot="collapsible-trigger"
      className={cn(
        "inline-flex min-h-11 w-full items-center justify-between gap-2 text-left text-sm",
        className,
      )}
      {...props}
    />
  );
}

export function CollapsiblePanel({ className, ...props }: CollapsiblePanelProps) {
  return (
    <CollapsiblePrimitive.Content
      data-slot="collapsible-panel"
      className={cn("overflow-hidden", className)}
      {...props}
    />
  );
}
