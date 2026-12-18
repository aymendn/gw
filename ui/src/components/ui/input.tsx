import * as React from "react"
import { cn } from "@/lib/utils"

function Input({ className, ...props }: React.ComponentProps<"input">) {
  return (
    <input
      data-slot="input"
      spellCheck={false}
      className={cn(
        "field w-full min-w-0",
        className
      )}
      {...props}
    />
  )
}

export { Input }
