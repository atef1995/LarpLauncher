import * as React from "react";
import { cva, type VariantProps } from "class-variance-authority";
import { cn } from "@/lib/utils";

const badgeVariants = cva(
  "inline-flex items-center gap-1.5 rounded-full border px-2 py-0.5 text-[11.5px] font-medium transition-colors whitespace-nowrap",
  {
    variants: {
      variant: {
        default: "border-primary/25 bg-primary/10 text-primary",
        secondary: "border-border bg-secondary text-secondary-foreground",
        destructive: "border-destructive/25 bg-destructive/10 text-destructive",
        outline: "border-border text-muted-foreground",
        cyan: "border-primary/25 bg-primary/10 text-primary",
        emerald: "border-emerald/25 bg-emerald/10 text-emerald",
        amber: "border-amber/25 bg-amber/10 text-amber",
        violet: "border-violet/25 bg-violet/10 text-violet",
        neutral: "border-border bg-secondary/60 text-muted-foreground",
      },
    },
    defaultVariants: { variant: "neutral" },
  },
);

export interface BadgeProps
  extends React.HTMLAttributes<HTMLSpanElement>,
    VariantProps<typeof badgeVariants> {
  dot?: boolean;
  pulse?: boolean;
}

function Badge({ className, variant, dot = false, pulse = false, children, ...props }: BadgeProps) {
  return (
    <span className={cn(badgeVariants({ variant }), className)} {...props}>
      {dot && (
        <span
          aria-hidden="true"
          className={cn(
            "h-1.5 w-1.5 rounded-full bg-current",
            pulse && "animate-[pulse-dot_1.4s_ease-in-out_infinite]",
          )}
        />
      )}
      {children}
    </span>
  );
}

export { Badge, badgeVariants };
