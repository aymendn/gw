import * as React from "react"
import { cva, type VariantProps } from "class-variance-authority"
import { Slot } from "radix-ui"
import { cn } from "@/lib/utils"

const buttonVariants = cva(
  "inline-flex shrink-0 select-none items-center justify-center gap-1.5 whitespace-nowrap rounded-[10px] font-medium outline-none transition-colors duration-75 focus-visible:ring-2 focus-visible:ring-primary focus-visible:ring-offset-2 focus-visible:ring-offset-background disabled:pointer-events-none disabled:opacity-40 [&_svg]:pointer-events-none [&_svg]:shrink-0 [&_svg:not([class*='size-'])]:size-4",
  {
    variants: {
      variant: {
        solid: "bg-foreground text-background shadow-sm hover:opacity-90",
        flat: "bg-foreground text-background hover:opacity-90",
        light: "text-default-500 hover:bg-default-100 hover:text-foreground",
        danger: "border border-danger-ink text-danger-ink hover:bg-danger/15 hover:text-danger-ink",
        "danger-flat": "bg-danger/15 text-danger-ink hover:bg-danger/25",
        bordered: "border border-default-200 bg-content1 text-foreground hover:bg-default-100",
      },
      size: {
        sm: "h-8 px-3 text-[13px]",
        md: "h-9 px-4",
        icon: "size-8 rounded-[9px]",
      },
    },
    defaultVariants: { variant: "flat", size: "sm" },
  }
)

function Button({
  className,
  variant,
  size,
  asChild = false,
  ...props
}: React.ComponentProps<"button"> & VariantProps<typeof buttonVariants> & { asChild?: boolean }) {
  const Comp = asChild ? Slot.Root : "button"
  return <Comp data-slot="button" className={cn(buttonVariants({ variant, size, className }))} {...props} />
}

export { Button, buttonVariants }
