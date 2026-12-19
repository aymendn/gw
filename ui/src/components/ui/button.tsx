import * as React from "react";
import { cva, type VariantProps } from "class-variance-authority";
import { Slot } from "radix-ui";
import { cn } from "@/lib/utils";

const buttonVariants = cva(
  "inline-flex shrink-0 select-none items-center justify-center gap-1.5 whitespace-nowrap rounded-full font-medium outline-none transition-[background-color,color,border-color,box-shadow,transform,opacity] duration-200 ease-fluid focus-visible:ring-2 focus-visible:ring-primary focus-visible:ring-offset-2 focus-visible:ring-offset-background motion-safe:active:scale-[0.97] disabled:pointer-events-none disabled:opacity-40 [&_svg]:pointer-events-none [&_svg]:shrink-0 [&_svg:not([class*='size-'])]:size-4",
  {
    variants: {
      variant: {
        solid: "bg-foreground text-background shadow-button hover:opacity-92",
        flat: "bg-foreground text-background shadow-card hover:opacity-90",
        light: "text-default-500 hover:bg-foreground/[0.06] hover:text-foreground dark:hover:bg-white/[0.08]",
        danger: "border border-danger-ink/60 text-danger-ink hover:bg-danger/12 hover:border-danger-ink",
        "danger-flat": "bg-danger/15 text-danger-ink hover:bg-danger/25",
        bordered:
          "bg-content1 text-foreground shadow-raised hover:bg-default-100 dark:bg-default-100 dark:hover:bg-default-200",
      },
      size: {
        sm: "h-8 px-3.5 text-[13px]",
        md: "h-9 px-4 text-[13.5px]",
        icon: "size-8",
        "icon-sm": "size-7 [&_svg:not([class*='size-'])]:size-3.5",
      },
    },
    defaultVariants: { variant: "flat", size: "sm" },
  },
);

function Button({
  className,
  variant,
  size,
  asChild = false,
  ...props
}: React.ComponentProps<"button"> & VariantProps<typeof buttonVariants> & { asChild?: boolean }) {
  const Comp = asChild ? Slot.Root : "button";
  return <Comp data-slot="button" className={cn(buttonVariants({ variant, size, className }))} {...props} />;
}

export { Button, buttonVariants };
