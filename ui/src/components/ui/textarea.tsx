import * as React from "react"
import { cn } from "@/lib/utils"

function Textarea({ className, ...props }: React.ComponentProps<"textarea">) {
  return (
    <textarea
      data-slot="textarea"
      spellCheck={false}
      className={cn(
        "w-full resize-none rounded-xl bg-transparent font-mono text-[12.5px] leading-[1.7] outline-none placeholder:text-default-400",
        className
      )}
      {...props}
    />
  )
}

export { Textarea }
