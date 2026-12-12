import * as React from "react"
import { cn } from "@/lib/utils"

/** HeroUI's "flat" input: filled, no border, a ring only when focused. */
function Input({ className, ...props }: React.ComponentProps<"input">) {
  return (
    <input
      data-slot="input"
      spellCheck={false}
      className={cn(
        "h-9 w-full min-w-0 rounded-xl bg-default-100 px-3 text-[13px] outline-none transition-colors placeholder:text-default-400 hover:bg-default-200/70 focus:bg-default-100 focus:ring-2 focus:ring-primary/60",
        className
      )}
      {...props}
    />
  )
}

export { Input }
