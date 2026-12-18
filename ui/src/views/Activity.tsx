import { useState } from "react";
import { ago, useApi, type Entry } from "@/api";
import { Badge } from "@/components/ui/badge";
import { Empty, Label, Skeleton } from "@/components/ui/section";

const tone = (r: string) =>
  r === "ok" ? "success" : r === "error" ? "danger" : r === "denied" || r === "declined" ? "warning" : "default";

const size = (n: number) => n < 1024 ? `${n}B` : `${(n / 1024).toFixed(1)}KB`;

export function CallRow({ e, app = true }: { e: Entry; app?: boolean }) {
  const [server, ...tool] = e.tool.split(".");
  const bytes = e.bytes_out ?? e.bytes_in;
  return (
    <div className="flex min-h-14 items-center gap-3 max-sm:grid max-sm:grid-cols-[auto_minmax(0,1fr)_auto_auto] max-sm:gap-y-1 max-sm:py-3 border-b border-divider text-[13px] tabular-nums last:border-b-0">
      <span className="w-10 shrink-0 text-default-400">{ago(e.at)}</span>
      <span className="block sm:w-28 shrink-0 truncate text-default-500">{e.client}</span>
      <div className="min-w-0 flex-1 max-sm:row-start-1 max-sm:col-span-4">
        <span className="block truncate font-mono text-[12px]" title={[e.tool, ...e.args].join(" ")}>
          {app && tool.length > 0 && <span className="text-default-500">{server}.</span>}
          {tool.length > 0 ? tool.join(".") : e.tool}
          {e.args.length > 0 && <span className="text-default-400"> {e.args.join(" ")}</span>}
        </span>
        {(bytes != null || e.truncated || e.policy_reason || e.error_kind) && (
          <div className="my-1 flex flex-wrap gap-1">
            {(bytes != null || e.truncated) && (
              <Badge tone={e.truncated ? "warning" : "default"}>
                {e.truncated && e.bytes_in != null && e.bytes_out != null && `${size(e.bytes_in)} → `}
                {bytes != null && size(bytes)}
                {e.truncated && " truncated"}
              </Badge>
            )}
            {e.policy_reason && <Badge>{e.policy_reason}</Badge>}
            {e.error_kind && <Badge tone="danger">{e.error_kind}</Badge>}
          </div>
        )}
      </div>
      <span className="shrink-0 text-default-400">{e.ms < 1000 ? `${e.ms}ms` : `${(e.ms / 1000).toFixed(1)}s`}</span>
      <Badge tone={tone(e.result)} className="min-w-16 justify-center">{e.result}</Badge>
    </div>
  );
}

export default function Activity() {
  const { data } = useApi<Entry[]>("/activity", 3000);
  const [filter, setFilter] = useState("All");
  const [query, setQuery] = useState("");
  const term = query.trim().toLowerCase();
  const calls = data?.filter(e => {
    if (filter === "Errors" && e.result !== "error") return false;
    if (filter === "Denied" && !["denied", "declined"].includes(e.result)) return false;
    return !term || [e.client, e.tool, ...e.args, e.policy_reason, e.error_kind].join(" ").toLowerCase().includes(term);
  });
  return (
    <section>
      <Label text="Recent calls" count={calls?.length} />
      <div className="mb-3 flex flex-wrap items-center gap-1">
        {["All", "Errors", "Denied"].map(name => (
          <button key={name} aria-pressed={filter === name} onClick={() => setFilter(name)}
            className="rounded-full px-3 py-1 text-xs text-default-500 hover:bg-default-100 aria-pressed:bg-primary/15 aria-pressed:text-primary">
            {name}
          </button>
        ))}
        <input type="search" aria-label="Search calls" placeholder="Search apps, tools, clients…"
          value={query} onChange={event => setQuery(event.target.value)}
          className="rounded-lg bg-default-100 px-3 py-1.5 text-xs sm:ml-auto max-sm:w-full" />
      </div>
      <div className="border-t border-divider">
        {!data && <Skeleton rows={8} h="h-9" />}
        {data?.length === 0 && <Empty>No calls yet.</Empty>}
        {!!data?.length && calls?.length === 0 && <Empty>No matching calls.</Empty>}
        {calls?.map((e, i) => <CallRow key={`${e.at}-${i}`} e={e} />)}
      </div>
    </section>
  );
}
