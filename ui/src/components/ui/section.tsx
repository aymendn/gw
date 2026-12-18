import type { ReactNode } from "react";
import { cn } from "@/lib/utils";

/** A small mono heading above a card. */
export function Label({ text, count, children, className }: { text: string; count?: number; children?: ReactNode; className?: string }) {
  return (
    <div className={cn("mb-2 flex h-7 items-center gap-2 px-1 font-medium text-[13px] first-letter:uppercase", className)}>
      <span>{text}</span>
      {count !== undefined && <span className="text-default-400">{count}</span>}
      <div className="ml-auto flex items-center gap-1">{children}</div>
    </div>
  );
}

export function Card({ children, className }: { children?: ReactNode; className?: string }) {
  return <div className={cn("overflow-hidden rounded-2xl bg-content1 shadow-card", className)}>{children}</div>;
}

export function Empty({ children }: { children: ReactNode }) {
  return <div className="px-4 py-6 text-center text-default-500">{children}</div>;
}

export function Skeleton({ rows, h = "h-11" }: { rows: number; h?: string }) {
  return (
    <div>
      {Array.from({ length: rows }, (_, i) => (
        <div key={i} className={cn("flex items-center gap-3 border-b border-divider px-4 last:border-b-0", h)}>
          <div className="size-2 rounded-full bg-default-200" />
          <div className="h-2 w-24 rounded-full bg-default-100" />
          <div className="h-2 w-40 rounded-full bg-default-100" />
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
