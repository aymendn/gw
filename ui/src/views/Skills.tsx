import AppIcon from "@/components/AppIcon";
import { useCallback, useEffect, useRef, useState } from "react";
import { ArrowUpRight, Download, Plus, Trash2 } from "lucide-react";
import { ConfirmDialog, NameDialog } from "@/components/ui/dialog";
import { del, put, refreshAll, setCached, useApi, type Skills as SkillsData } from "@/api";
import { useRun } from "@/run";
import { go } from "@/router";
import { cn } from "@/lib/utils";
import { Button } from "@/components/ui/button";
import { Code } from "@/components/code";
import { Card, Label } from "@/components/ui/section";

type Pick = { name: string; kind: "notes" | "skill" | "offered"; about?: string; app?: string };

const NEW_SKILL = (name: string) =>
  `---\ndescription: What it's for. Agents see only this line until they need it.\n---\n\n# ${name}\n\n`;

function find(data: SkillsData, name: string): Pick | null {
  for (const a of data.apps) {
    const title = a.title ?? a.app;
    if (a.app === name) return { name, kind: "notes", app: title };
    const s = a.skills.find((s) => s.name === name);
    if (s) return { name, kind: "skill", about: s.about, app: title };
    const o = a.offered.find((s) => s.name === name);
    if (o) return { name, kind: "offered", about: o.about, app: title };
  }
  const g = data.general.find((s) => s.name === name);
  return g ? { name, kind: "skill", about: g.about } : null;
}

export default function Skills({ name }: { name: string | null }) {
  const { data } = useApi<SkillsData>("/skills");
  const run = useRun();
  const [naming, setNaming] = useState<string | null>(null);

  const first = data?.apps[0]?.app ?? data?.general[0]?.name;
  const pick = data ? find(data, name ?? first ?? "") : null;

  const item = (p: string, label: string, sub?: string) => (
    <button
      key={p}
      aria-current={pick?.name === p ? "page" : undefined}
      onClick={() => go(`skills/${p}`)}
      className={cn(
        "flex h-8 w-full items-center gap-2 rounded-lg px-2.5 text-left hover:bg-default-100",
        pick?.name === p && "bg-default-100 text-foreground font-medium",
      )}
    >
      <span className="truncate text-[13px]" title={label}>{label}</span>
      {sub && <span className="ml-auto shrink-0 font-mono text-[10px] text-default-400">{sub}</span>}
    </button>
  );

  const create = async (raw: string) => {
    const n = raw.trim().toLowerCase().replace(/\s+/g, "-");
    setNaming(null);
    if (!n) return;
    await put("/skill", { name: n, text: NEW_SKILL(n) });
    await refreshAll();
    go(`skills/${n}`);
  };

  return (
    <div className="grid sm:grid-cols-[minmax(170px,27%)_minmax(0,1fr)] gap-5 sm:h-[max(320px,calc(100dvh-clamp(64px,10dvh,98px)-77px))]">
      <aside className="min-w-0 space-y-4 max-sm:max-h-56 overflow-auto overscroll-contain pr-2">
        <Label className="sticky top-0 z-10 bg-background pb-2" text="Skill library">
          <Button variant="light" size="icon" aria-label="New skill" title="New skill" onClick={() => setNaming("")}><Plus /></Button>
        </Label>
        <NameDialog open={naming !== null} title="New skill" action="Create skill" placeholder="my-skill"
          value={naming ?? ""} onChange={setNaming} onClose={() => setNaming(null)} onSubmit={create}>
          Use a name like meeting-notes, or app/name to keep it with a specific app.
        </NameDialog>
        {data?.apps.map((a) => (
          <div key={a.app}>
            <button onClick={() => go(`apps/${a.app}`)} className="group mb-1.5 flex w-full items-center gap-2 px-2.5 text-[13px] font-medium hover:text-foreground">
              <AppIcon name={a.app} small />{a.title ?? a.app}
              <ArrowUpRight className="size-3 opacity-0 group-hover:opacity-100" />
            </button>
            {item(a.app, "notes", a.notes ? undefined : "empty")}
            {a.skills.map((s) => item(s.name, s.name.split("/").pop()!))}
            {a.offered.map((s) => item(s.name, s.name.split("/").pop()!, "app"))}
            {a.missing.map((m) => (
              <button
                key={m}
                onClick={() => run(["skills", "add", m])}
                className="group flex h-8 w-full items-center gap-2 rounded-lg px-2.5 text-left text-default-400 hover:bg-default-100 hover:text-foreground"
                title="download from the app's maker"
              >
                <span className="truncate font-mono text-[12px]">{m.split("/").pop()}</span>
                <Download className="ml-auto size-3 group-hover:text-primary" />
              </button>
            ))}
          </div>
        ))}
        {data && data.general.length > 0 && (
          <div>
            <div className="mb-0.5 px-2.5 text-[11px] font-medium text-default-500">for anything</div>
            {data.general.map((s) => item(s.name, s.name))}
          </div>
        )}
      </aside>
      <section className="min-h-0 min-w-0">
        {pick?.kind === "offered" ? (
          <Card className="p-5">
            <div className="font-mono text-[13px]">{pick.name}</div>
            <p className="mt-2 text-default-500">{pick.about}</p>
            <p className="mt-4 text-[12px] text-default-400">This one comes from the app itself, so there is nothing to edit or download.</p>
          </Card>
        ) : pick ? (
          <Editor key={pick.name} pick={pick} onDeleted={() => go("skills", true)} />
        ) : (
          <Card className="h-[60dvh] sm:h-full min-h-80" />
        )}
      </section>
    </div>
  );
}

function Editor({ pick, onDeleted }: { pick: Pick; onDeleted: () => void }) {
  const path = `/skill?name=${encodeURIComponent(pick.name)}`;
  const { data } = useApi<{ text: string }>(path);
  const [text, setText] = useState<string | null>(data?.text ?? null);
  const [status, setStatus] = useState("");
  const [confirm, setConfirm] = useState(false);
  const pending = useRef<string | null>(null);
  const timer = useRef(0);

  useEffect(() => {
    if (text === null && data) setText(data.text);
  }, [data, text]);

  const flush = useCallback(async () => {
    clearTimeout(timer.current);
    const value = pending.current;
    if (value === null) return;
    pending.current = null;
    setCached(path, { text: value });
    setStatus("saving");
    try {
      await put("/skill", { name: pick.name, text: value });
      setStatus("saved");
    } catch (e) {
      setStatus((e as Error).message);
    }
  }, [path, pick.name]);

  useEffect(() => () => { flush(); }, [flush]);

  const change = (value: string) => {
    setText(value);
    pending.current = value;
    setStatus("");
    clearTimeout(timer.current);
    timer.current = window.setTimeout(flush, 500);
  };

  const hint = pick.kind === "notes"
    ? `How do you like ${pick.app} used? Write it in plain words. Agents read this before they use ${pick.app}.`
    : "";

  return (
    <Card className="flex h-[60dvh] sm:h-full min-h-80 flex-col">
      <div className="flex h-10 shrink-0 items-center gap-2 border-b border-divider px-4 font-mono text-[11.5px]">
        <span className="hidden lg:inline text-default-500">~/.gw/skills/</span>
        <span className="truncate">{pick.kind === "notes" ? `${pick.name}.md` : pick.name}</span>
        <span className={cn("ml-auto text-default-400", status && !["saving", "saved"].includes(status) && "text-danger-ink")}>
          {status}
        </span>
        {pick.kind === "skill" && (
          <>
            <Button variant="light" size="icon" title="Delete skill" onClick={() => setConfirm(true)}><Trash2 /></Button>
            <ConfirmDialog open={confirm} onClose={() => setConfirm(false)} title="Delete skill?" action="Delete skill" onConfirm={async () => {
              await del(path);
              await refreshAll();
              onDeleted();
            }}>This permanently removes {pick.name} from your skill library.</ConfirmDialog>
          </>
        )}
      </div>
      {text === null ? <div className="flex-1" /> : (
        <Code value={text} language="markdown" onChange={change} onBlur={flush} onSave={flush} placeholder={hint} />
      )}
    </Card>
  );
}
