import * as React from "react";
import { cva, type VariantProps } from "class-variance-authority";
import { cn } from "@/lib/utils";

const badgeVariants = cva(
  "inline-flex h-5 w-fit shrink-0 items-center gap-1 whitespace-nowrap rounded-full px-2 font-medium text-[11px] leading-none",
  {
    variants: {
      tone: {
        default: "bg-default-100 text-default-500 dark:bg-default-200/70",
        primary: "bg-primary/14 text-primary",
        success: "bg-success/15 text-success-ink",
        warning: "bg-warning/16 text-warning-ink",
        danger: "bg-danger/14 text-danger-ink",
      },
    },
    defaultVariants: { tone: "default" },
  },
);

function Badge({ className, tone, ...props }: React.ComponentProps<"span"> & VariantProps<typeof badgeVariants>) {
  return <span data-slot="badge" className={cn(badgeVariants({ tone }), className)} {...props} />;
}

export { Badge, badgeVariants };
