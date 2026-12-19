import type { ReactNode } from "react";
import { cn } from "@/lib/utils";

export function Label({
  text,
  count,
  children,
  className,
}: {
  text: string;
  count?: number;
  children?: ReactNode;
  className?: string;
}) {
  return (
    <div className={cn("mb-3 flex min-h-7 items-center gap-2 text-[15px] font-semibold tracking-tight", className)}>
      <span>{text}</span>
      {count !== undefined && <span className="text-[13px] font-normal text-default-400 tabular-nums">{count}</span>}
      <div className="ml-auto flex items-center gap-1.5">{children}</div>
    </div>
  );
}

export function Card({ children, className }: { children?: ReactNode; className?: string }) {
  return (
    <div className={cn("min-w-0 overflow-hidden rounded-2xl border border-divider bg-content1", className)}>
      {children}
    </div>
  );
}

export function Empty({ children }: { children: ReactNode }) {
  return (
    <div className="rounded-2xl border border-dashed border-divider px-6 py-12 text-center text-default-500">
      {children}
    </div>
  );
}

export function Skeleton({ rows, h = "h-12" }: { rows: number; h?: string }) {
  return (
    <div className="overflow-hidden rounded-2xl border border-divider bg-content1">
      {Array.from({ length: rows }, (_, i) => (
        <div key={i} className={cn("flex items-center gap-3 border-b border-divider px-4 last:border-b-0", h)}>
          <div className="size-8 animate-pulse rounded-xl bg-default-100" />
          <div className="space-y-1.5">
            <div className="h-2.5 w-28 animate-pulse rounded-full bg-default-100" />
            <div className="h-2 w-44 animate-pulse rounded-full bg-default-100/70" />
          </div>
        </div>
      ))}
    </div>
  );
}

/** The status dot used for apps everywhere. */
export function Dot({ tone }: { tone: "off" | "bad" | "live" | "ok" }) {
  return (
    <span
      className={cn(
        "block size-2 shrink-0 rounded-full",
        tone === "off" && "bg-default-300",
        tone === "bad" && "bg-danger",
        tone === "live" && "bg-success shadow-[0_0_6px] shadow-success/70",
        tone === "ok" && "bg-success/55",
      )}
    />
  );
}
