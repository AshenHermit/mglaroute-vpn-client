import { Tabs as TabsPrimitive } from "@animate-ui/react/primitives/radix-ui";
import type {
  TabsContentProps,
  TabsListProps,
  TabsProps,
  TabsTriggerProps,
} from "@animate-ui/react/primitives/radix-ui/tabs";
import type { ComponentProps } from "react";
import { cn } from "../../lib/utils";

export type { TabsContentProps, TabsListProps, TabsProps, TabsTriggerProps };

/** Installed Animate UI Tabs renders its sliding indicator inside TabsList. */
export type TabsContentsProps = ComponentProps<"div">;
/** @deprecated Installed Tabs has no separate highlight; indicator is automatic. */
export type TabsHighlightProps = ComponentProps<"div">;
/** @deprecated Installed Tabs has no separate highlight item; indicator is automatic. */
export type TabsHighlightItemProps = ComponentProps<"div"> & { value?: string };

export function Tabs(props: TabsProps) {
  return <TabsPrimitive.Root data-slot="tabs" {...props} />;
}

export function TabsList({ className, ...props }: TabsListProps) {
  return (
    <TabsPrimitive.List
      data-slot="tabs-list"
      className={cn("relative isolate", className)}
      {...props}
    />
  );
}

export function TabsTrigger({ className, ...props }: TabsTriggerProps) {
  return (
    <TabsPrimitive.Trigger
      data-slot="tabs-trigger"
      className={cn(
        "inline-flex min-h-11 items-center justify-center rounded-md px-3 text-xs font-medium text-muted-foreground",
        className,
      )}
      {...props}
    />
  );
}

/** Compatibility shim: the animated indicator is emitted automatically by TabsList. */
export function TabsHighlight({ className, ...props }: TabsHighlightProps) {
  return <div data-slot="tabs-highlight" className={className} {...props} />;
}

/** Compatibility shim: triggers must be direct children of TabsList for the indicator. */
export function TabsHighlightItem({ className, ...props }: TabsHighlightItemProps) {
  return <div data-slot="tabs-highlight-item" className={className} {...props} />;
}

export function TabsContents({ className, ...props }: TabsContentsProps) {
  return (
    <div data-slot="tabs-contents" className={cn("min-h-0 flex-1", className)} {...props} />
  );
}

export function TabsContent({ className, ...props }: TabsContentProps) {
  return (
    <TabsPrimitive.Content
      data-slot="tabs-content"
      className={cn("h-full min-h-0 overflow-y-auto", className)}
      {...props}
    />
  );
}
