import { useState } from "react";
import { ago, useApi, type Entry } from "@/api";
import { Badge } from "@/components/ui/badge";
import { SearchInput } from "@/components/ui/input";
import { Segmented } from "@/components/ui/segmented";
import { Empty, Label, Skeleton } from "@/components/ui/section";

const tone = (r: string) =>
  r === "ok" ? "success" : r === "error" ? "danger" : r === "denied" || r === "declined" ? "warning" : "default";

const size = (n: number) => (n < 1024 ? `${n}B` : `${(n / 1024).toFixed(1)}KB`);

export function CallRow({ e, app = true }: { e: Entry; app?: boolean }) {
  const [server, ...tool] = e.tool.split(".");
  const bytes = e.bytes_out ?? e.bytes_in;
  return (
    <div className="flex min-h-14 items-center gap-3 border-b border-divider py-2.5 text-[13px] tabular-nums last:border-b-0 max-sm:grid max-sm:grid-cols-[auto_minmax(0,1fr)_auto_auto] max-sm:gap-y-1">
      <span className="w-10 shrink-0 text-default-400">{ago(e.at)}</span>
      <span className="block shrink-0 truncate text-default-500 sm:w-28">{e.client}</span>
      <div className="min-w-0 flex-1 max-sm:col-span-4 max-sm:row-start-1">
        <span className="block truncate font-mono text-[12px]" title={[e.tool, ...e.args].join(" ")}>
          {app && tool.length > 0 && <span className="text-default-500">{server}.</span>}
          {tool.length > 0 ? tool.join(".") : e.tool}
          {e.args.length > 0 && <span className="text-default-400"> {e.args.join(" ")}</span>}
        </span>
        {(bytes != null || e.truncated || e.policy_reason || e.error_kind) && (
          <div className="mt-1 flex flex-wrap gap-1">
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
      <Badge tone={tone(e.result)} className="min-w-16 justify-center">
        {e.result}
      </Badge>
    </div>
  );
}

export default function Activity() {
  const { data } = useApi<Entry[]>("/activity", 3000);
  const [filter, setFilter] = useState<"All" | "Errors" | "Denied">("All");
  const [query, setQuery] = useState("");
  const term = query.trim().toLowerCase();
  const calls = data?.filter((e) => {
    if (filter === "Errors" && e.result !== "error") return false;
    if (filter === "Denied" && !["denied", "declined"].includes(e.result)) return false;
    return !term || [e.client, e.tool, ...e.args, e.policy_reason, e.error_kind].join(" ").toLowerCase().includes(term);
  });

  return (
    <section className="space-y-4">
      <div className="flex flex-wrap items-center justify-between gap-2.5">
        <Segmented
          id="activity-filter"
          aria-label="Filter calls"
          value={filter}
          onChange={setFilter}
          options={[
            { value: "All", label: "All", count: data?.length },
            { value: "Errors", label: "Errors", count: data?.filter((e) => e.result === "error").length },
            {
              value: "Denied",
              label: "Denied",
              count: data?.filter((e) => ["denied", "declined"].includes(e.result)).length,
            },
          ]}
        />
        <SearchInput
          value={query}
          onChange={setQuery}
          placeholder="Search apps, tools, clients…"
          ariaLabel="Search calls"
          className="sm:max-w-64"
        />
      </div>

      <Label text="Recent calls" count={calls?.length} className="mb-1" />

      {!data ? (
        <Skeleton rows={6} h="h-12" />
      ) : data.length === 0 ? (
        <Empty>No calls yet.</Empty>
      ) : calls?.length === 0 ? (
        <Empty>No matching calls.</Empty>
      ) : (
        <div className="overflow-hidden rounded-2xl border border-divider bg-content1 px-4 sm:px-5">
          {calls?.map((e, i) => (
            <CallRow key={`${e.at}-${i}`} e={e} />
          ))}
        </div>
      )}
    </section>
  );
}
