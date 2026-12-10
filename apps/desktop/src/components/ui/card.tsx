import type { HTMLAttributes } from "react";
import { cn } from "../../lib/utils";

export type CardProps = {
  scrollableBody?: boolean
} & HTMLAttributes<HTMLDivElement>;

export function Card({ className, scrollableBody=false, ...props }: CardProps) {
  return (
    <div
      data-slot="card"
      className={cn(
        "rounded-xl border border-border bg-card p-4 text-foreground shadow-xs",
        scrollableBody && "max-h-full grid grid-rows-[auto_1fr] [&_.card-content]:overflow-y-auto [&_.card-content]:max-h-full",
        className,
      )}
      {...props}
    />
  );
}

export function CardHeader({
  className,
  children,
  ...props
}: HTMLAttributes<HTMLDivElement>) {
  return (
    <div
      data-slot="card-header"
      className={cn("mb-2 flex items-center justify-between gap-2", className)}
      {...props}
    >
      {children}
    </div>
  );
}

export function CardTitle({
  className,
  children,
  ...props
}: HTMLAttributes<HTMLHeadingElement>) {
  return (
    <h3
      data-slot="card-title"
      className={cn("text-sm font-semibold text-foreground", className)}
      {...props}
    >
      {children}
    </h3>
  );
}

export function CardDescription({
  className,
  ...props
}: HTMLAttributes<HTMLParagraphElement>) {
  return (
    <p
      data-slot="card-description"
      className={cn("text-xs text-muted-foreground", className)}
      {...props}
    />
  );
}

export function CardContent({
  className,
  children,
  ...props
}: HTMLAttributes<HTMLDivElement>) {
  return (
    <div data-slot="card-content" className={cn("card-content text-sm text-foreground", className)} {...props}>
      {children}
    </div>
  );
}
