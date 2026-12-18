import { ago, useApi, type Entry } from "@/api";
import { Badge } from "@/components/ui/badge";
import { Empty, Label, Skeleton } from "@/components/ui/section";

const tone = (r: string) =>
  r === "ok" ? "success" : r === "error" ? "danger" : r === "denied" || r === "declined" ? "warning" : "default";

export function CallRow({ e, app = true }: { e: Entry; app?: boolean }) {
  const [server, ...tool] = e.tool.split(".");
  return (
    <div className="flex min-h-14 items-center gap-3 max-sm:grid max-sm:grid-cols-[auto_minmax(0,1fr)_auto_auto] max-sm:gap-y-1 max-sm:py-3 border-b border-divider text-[13px] tabular-nums last:border-b-0">
      <span className="w-10 shrink-0 text-default-400">{ago(e.at)}</span>
      <span className="block sm:w-28 shrink-0 truncate text-default-500">{e.client}</span>
      <span className="min-w-0 flex-1 truncate max-sm:row-start-1 max-sm:col-span-4 font-mono text-[12px]" title={[e.tool, ...e.args].join(" ")}>
        {app && tool.length > 0 && <span className="text-default-500">{server}.</span>}
        {tool.length > 0 ? tool.join(".") : e.tool}
        {e.args.length > 0 && <span className="text-default-400"> {e.args.join(" ")}</span>}
      </span>
      <span className="shrink-0 text-default-400">{e.ms < 1000 ? `${e.ms}ms` : `${(e.ms / 1000).toFixed(1)}s`}</span>
      <Badge tone={tone(e.result)} className="min-w-16 justify-center">{e.result}</Badge>
    </div>
  );
}

export default function Activity() {
  const { data } = useApi<Entry[]>("/activity", 3000);
  return (
    <section>
      <Label text="Recent calls" count={data?.length} />
      <div className="border-t border-divider">
        {!data && <Skeleton rows={8} h="h-9" />}
        {data?.length === 0 && <Empty>No calls yet.</Empty>}
        {data?.map((e, i) => <CallRow key={`${e.at}-${i}`} e={e} />)}
      </div>
    </section>
  );
}
