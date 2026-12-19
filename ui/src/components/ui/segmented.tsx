import { motion } from "motion/react";
import type { ReactNode } from "react";
import { cn } from "@/lib/utils";

export type SegmentedOption<T extends string | number> = {
  value: T;
  label: ReactNode;
  shortLabel?: ReactNode;
  icon?: ReactNode;
  count?: number;
  disabled?: boolean;
};

/** Pill segmented control with a fluid spring active indicator. */
export function Segmented<T extends string | number>({
  id,
  value,
  onChange,
  options,
  size = "default",
  className,
  "aria-label": ariaLabel,
}: {
  id: string;
  value: T;
  onChange: (value: T) => void;
  options: SegmentedOption<T>[];
  size?: "default" | "sm";
  className?: string;
  "aria-label"?: string;
}) {
  return (
    <div
      role="tablist"
      aria-label={ariaLabel}
      className={cn(
        "relative inline-flex w-fit max-w-full items-center gap-0.5 overflow-x-auto rounded-full bg-foreground/[0.048] p-1 [scrollbar-width:none] dark:bg-white/[0.06]",
        className,
      )}
    >
      {options.map((opt) => {
        const active = opt.value === value;
        return (
          <button
            key={String(opt.value)}
            type="button"
            role="tab"
            aria-selected={active}
            disabled={opt.disabled}
            onClick={() => !opt.disabled && onChange(opt.value)}
            className={cn(
              "relative z-[1] inline-flex shrink-0 items-center justify-center gap-1.5 rounded-full font-medium whitespace-nowrap transition-colors duration-150 outline-none focus-visible:ring-2 focus-visible:ring-primary/40 disabled:opacity-40 [&_svg]:size-3.5 [&_svg]:shrink-0",
              size === "sm" ? "h-7 px-2.5 text-[12px]" : "h-7.5 px-3 text-[13px]",
              active ? "text-foreground" : "text-default-500 hover:text-foreground",
            )}
          >
            {active && (
              <motion.span
                layoutId={`seg-${id}`}
                transition={{ type: "spring", stiffness: 520, damping: 38, mass: 0.8 }}
                className="absolute inset-0 -z-10 rounded-full bg-content1 shadow-raised dark:bg-default-200"
              />
            )}
            {opt.icon}
            {opt.shortLabel ? (
              <>
                <span className="max-sm:hidden">{opt.label}</span>
                <span className="sm:hidden">{opt.shortLabel}</span>
              </>
            ) : (
              <span>{opt.label}</span>
            )}
            {opt.count !== undefined && (
              <span
                className={cn(
                  "text-[11.5px] tabular-nums",
                  active ? "text-default-500" : "text-default-400",
                )}
              >
                {opt.count}
              </span>
            )}
          </button>
        );
      })}
    </div>
  );
}
