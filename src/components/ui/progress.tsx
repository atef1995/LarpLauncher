import * as React from "react";
import * as ProgressPrimitive from "@radix-ui/react-progress";
import { cn } from "@/lib/utils";

function Progress({
  className,
  value,
  indeterminate = false,
  tone = "cyan",
  ...props
}: React.ComponentProps<typeof ProgressPrimitive.Root> & {
  value?: number;
  indeterminate?: boolean;
  tone?: "cyan" | "emerald" | "amber";
}) {
  const bar = {
    cyan: "bg-primary",
    emerald: "bg-emerald",
    amber: "bg-amber",
  }[tone];

  return (
    <ProgressPrimitive.Root
      className={cn("relative h-1.5 w-full overflow-hidden rounded-full bg-white/5", className)}
      value={indeterminate ? undefined : value}
      {...props}
    >
      <ProgressPrimitive.Indicator
        className={cn(
          "h-full flex-1 rounded-full transition-[width] duration-200",
          bar,
          indeterminate && "w-[38%] animate-[shimmer_1.4s_linear_infinite]",
        )}
        style={{
          transform: indeterminate ? undefined : `translateX(-${100 - (value ?? 0)}%)`,
        }}
      />
    </ProgressPrimitive.Root>
  );
}

export { Progress };
