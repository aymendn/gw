import * as React from "react";
import { Search, X } from "lucide-react";
import { cn } from "@/lib/utils";

function Input({ className, ...props }: React.ComponentProps<"input">) {
  return <input data-slot="input" spellCheck={false} className={cn("field w-full min-w-0", className)} {...props} />;
}

function SearchInput({
  value,
  onChange,
  placeholder = "Search",
  ariaLabel = "Search",
  className,
}: {
  value: string;
  onChange: (value: string) => void;
  placeholder?: string;
  ariaLabel?: string;
  className?: string;
}) {
  return (
    <div className={cn("group relative flex-1", className)}>
      <Search className="pointer-events-none absolute top-1/2 left-3 size-3.5 -translate-y-1/2 text-default-400 transition-colors group-focus-within:text-foreground" />
      <input
        type="search"
        spellCheck={false}
        aria-label={ariaLabel}
        placeholder={placeholder}
        value={value}
        onChange={(e) => onChange(e.target.value)}
        onKeyDown={(e) => {
          if (e.key === "Escape" && value) {
            e.stopPropagation();
            onChange("");
          }
        }}
        className="h-9 w-full min-w-0 rounded-full border border-transparent bg-foreground/[0.045] pr-8 pl-8.5 text-[13px] outline-none transition-[background-color,border-color,box-shadow] duration-200 placeholder:text-default-400 hover:bg-foreground/[0.06] focus:border-default-300 focus:bg-content1 focus:shadow-raised focus:ring-2 focus:ring-primary/20 dark:bg-white/[0.06] dark:hover:bg-white/[0.08] dark:focus:bg-content1 [&::-webkit-search-cancel-button]:hidden"
      />
      {value && (
        <button
          type="button"
          aria-label="Clear search"
          onClick={() => onChange("")}
          className="absolute top-1/2 right-2 flex size-5 -translate-y-1/2 items-center justify-center rounded-full text-default-400 hover:bg-default-200/70 hover:text-foreground"
        >
          <X className="size-3" />
        </button>
      )}
    </div>
  );
}

export { Input, SearchInput };
