import { useEffect, useRef, useState } from "react";
import { ChevronRight, Plus } from "lucide-react";
import { dotOf, plural, type AppRow, type State } from "@/api";
import { go } from "@/router";
import { cn } from "@/lib/utils";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Dialog } from "@/components/ui/dialog";
import { Card, Dot, Empty, Label, Skeleton } from "@/components/ui/section";
import AppDialog from "./AppDialog";
import AddDialog from "./AddDialog";

/** Keeps showing the last value while a dialog animates closed. */
function useLast<T>(value: T | null): T | null {
  const last = useRef(value);
  if (value !== null) last.current = value;
  return last.current;
}

export default function Apps({ state, route }: { state?: State; route: string[] }) {
  const apps = state?.apps ?? [];
  const [sel, setSel] = useState(-1);
  const adding = route[0] === "add";
  const open = route[0] && !adding ? route[0] : null;
  const shown = useLast(open);
  const dialog = adding || open !== null;

  // ↑↓ or j/k to move, Enter to open, a to add.
  useEffect(() => {
    const key = (e: KeyboardEvent) => {
      if (dialog || (e.target as HTMLElement).closest("input, textarea") || e.metaKey || e.ctrlKey) return;
      if (e.key === "ArrowDown" || e.key === "j") { e.preventDefault(); setSel((s) => Math.min(apps.length - 1, s + 1)); }
      if (e.key === "ArrowUp" || e.key === "k") { e.preventDefault(); setSel((s) => Math.max(0, s - 1)); }
      if (e.key === "Enter" && apps[sel]) go(`apps/${apps[sel].id}`);
      if (e.key === "a") { e.preventDefault(); go("apps/add"); }
    };
    addEventListener("keydown", key);
    return () => removeEventListener("keydown", key);
  }, [apps, sel, dialog]);

  // Apps with several accounts and none picked: agents will have to ask.
  const undecided = [...new Set(apps.filter((a) => a.accounts > 1).map((a) => a.app))]
    .filter((app) => !apps.some((a) => a.app === app && a.default));

  return (
    <div className="space-y-3">
      {state?.notices.map((n) => (
        <div key={n} className="flex items-center gap-2 rounded-xl bg-warning/10 px-3 py-2 font-mono text-[12px] text-warning-ink">
          <span>!</span>{n}
        </div>
      ))}
      <section>
        <Label text="connected" count={state ? apps.length : undefined}>
          <Button variant="light" onClick={() => go("apps/add")}>
            <Plus />add<kbd className="ml-0.5 font-mono text-[10px] text-default-400">a</kbd>
          </Button>
        </Label>
        <Card>
          {!state && <Skeleton rows={5} />}
          {state && apps.length === 0 && (
            <Empty>
              Nothing connected yet.{" "}
              <button className="text-primary hover:underline" onClick={() => go("apps/add")}>Add an app</button>
            </Empty>
          )}
          {apps.map((a, i) => <Row key={a.id} a={a} selected={sel === i} active={shown === a.id && open !== null} />)}
        </Card>
        {undecided.map((app) => (
          <p key={app} className="mt-2 px-1 text-[12px] text-default-500">
            <span className="font-mono text-foreground">{app}</span> has several accounts and no default, so agents will ask you which one.{" "}
            <button className="text-primary hover:underline" onClick={() => go(`apps/${app}/edit`)}>Pick a default</button>
          </p>
        ))}
      </section>

      <Dialog open={open !== null} onClose={() => go("apps")} title={shown ?? "app"} wide>
        {shown && <AppDialog id={shown} state={state} editing={route[1] === "edit"} />}
      </Dialog>
      <Dialog open={adding} onClose={() => go("apps")} title="Add an app">
        <AddDialog preset={route[0] === "add" ? route[1] ?? null : null} />
      </Dialog>
    </div>
  );
}

function Row({ a, selected, active }: { a: AppRow; selected: boolean; active: boolean }) {
  return (
    <button
      onClick={() => go(`apps/${a.id}`)}
      className={cn(
        "group flex h-11 w-full items-center gap-3 border-b border-divider px-4 text-left transition-colors duration-150 last:border-b-0 hover:bg-default-50",
        (selected || active) && "bg-default-100 hover:bg-default-100 dark:bg-default-200/60 dark:hover:bg-default-200/60",
      )}
    >
      <Dot tone={dotOf(a)} />
      <span className="flex w-44 shrink-0 items-center gap-1.5">
        <span className="truncate font-mono text-[13px] font-medium">{a.id}</span>
        {a.alias && <Badge tone="primary">{a.alias}</Badge>}
      </span>
      <span className={cn("min-w-0 flex-1 truncate", a.problem ? "font-mono text-[11.5px] text-danger-ink" : "text-default-500")}>
        {a.problem ?? a.about ?? a.title ?? ""}
      </span>
      <span className="flex shrink-0 items-center gap-1.5">
        {a.default && a.accounts > 1 && <Badge tone="success">default</Badge>}
        {!a.enabled && <Badge>off</Badge>}
        {a.tools !== null && <Badge>{plural(a.tools, "tool")}</Badge>}
        {a.skills > 0 && <Badge tone="primary">{plural(a.skills, "skill")}</Badge>}
      </span>
      <ChevronRight className="size-3.5 shrink-0 text-default-300 transition-transform duration-200 group-hover:translate-x-0.5 group-hover:text-default-500" />
    </button>
  );
}
