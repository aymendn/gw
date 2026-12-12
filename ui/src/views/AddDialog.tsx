import { useMemo, useState } from "react";
import { ArrowLeft, Check, Plus, Search } from "lucide-react";
import { useApi, type CatalogApp } from "@/api";
import { useRun } from "@/run";
import { go } from "@/router";
import { cn } from "@/lib/utils";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";

function nameFromUrl(url: string): string {
  try {
    const parts = new URL(url).hostname.split(".").filter((p) => !["www", "mcp", "api", "com", "co", "io", "dev", "app", "ai", "org", "net", "uk"].includes(p));
    return (parts.at(-1) ?? "app").replace(/[^a-z0-9_-]/gi, "").toLowerCase() || "app";
  } catch {
    return "";
  }
}

export default function AddDialog({ preset }: { preset: string | null }) {
  const run = useRun();
  const { data: catalog } = useApi<CatalogApp[]>("/catalog");
  const [q, setQ] = useState("");
  const [sel, setSel] = useState(0);
  const [another, setAnother] = useState<string | null>(preset);
  const [label, setLabel] = useState("");

  const url = /^https:\/\/\S+$/.test(q.trim()) ? q.trim() : null;
  const found = useMemo(() => {
    const words = q.toLowerCase().split(/\s+/).filter(Boolean);
    const text = q.trim().toLowerCase();
    // Its own name first, then its title, then anything that mentions it.
    const rank = (a: CatalogApp) =>
      a.name === text ? 0 : a.name.startsWith(text) ? 1 : `${a.name} ${a.title}`.toLowerCase().includes(text) ? 2 : 3;
    return (catalog ?? [])
      .filter((a) => words.every((w) => `${a.name} ${a.title} ${a.about} ${a.tags}`.toLowerCase().includes(w)))
      .sort((a, b) => rank(a) - rank(b) || Number(a.added) - Number(b.added));
  }, [catalog, q]);

  const start = (args: string[]) => { run(args); go("apps"); };
  const pick = (a: CatalogApp) => (a.added ? setAnother(a.name) : start(["add", a.name]));

  if (another) {
    const app = catalog?.find((a) => a.name === another);
    const name = label.trim().toLowerCase();
    return (
      <form key="account" className="animate-view" onSubmit={(e) => { e.preventDefault(); if (name) start(["add", another, "--account", name]); }}>
        <div className="flex items-center gap-2 px-5 pt-4 pr-14">
          {!preset && <Button type="button" variant="light" size="icon" onClick={() => setAnother(null)} aria-label="back"><ArrowLeft /></Button>}
          <span className="text-[14px] font-semibold">Another {app?.title ?? another} account</span>
        </div>
        <div className="px-6 pt-4 pb-5">
          <div className="mb-1.5 text-[12.5px] font-medium">Name it</div>
          <Input autoFocus value={label} onChange={(e) => setLabel(e.target.value.replace(/[^\w-]/g, ""))} placeholder="work" className="font-mono text-[12.5px]" />
          <p className="mt-2 text-[12px] leading-relaxed text-default-500">
            It's added as <span className="font-mono text-foreground">{another}-{name || "work"}</span>, and agents can ask for it by that name. You'll sign in with the other account next, so check which one your browser picks.
          </p>
        </div>
        <div className="flex justify-end gap-2 border-t border-divider px-6 py-3.5">
          <Button type="button" variant="light" size="md" onClick={() => (preset ? go("apps") : setAnother(null))}>Cancel</Button>
          <Button type="submit" variant="solid" size="md" disabled={!name}>Add and sign in</Button>
        </div>
      </form>
    );
  }

  return (
    <div key="search" className="animate-view">
      <div className="flex items-center gap-2.5 border-b border-divider px-5 pr-14">
        <Search className="size-4 shrink-0 text-default-400" />
        <input
          autoFocus
          spellCheck={false}
          value={q}
          onChange={(e) => { setQ(e.target.value); setSel(0); }}
          onKeyDown={(e) => {
            if (e.key === "ArrowDown") { e.preventDefault(); setSel((s) => Math.min(found.length - 1, s + 1)); }
            if (e.key === "ArrowUp") { e.preventDefault(); setSel((s) => Math.max(0, s - 1)); }
            if (e.key === "Enter") {
              if (url) start(["add", nameFromUrl(url), url]);
              else if (found[sel]) pick(found[sel]);
            }
          }}
          placeholder="Search apps, or paste an MCP server's https:// address"
          className="h-13 flex-1 bg-transparent text-[13.5px] outline-none placeholder:text-default-400"
        />
      </div>
      <div className="max-h-[min(420px,60vh)] overflow-y-auto p-1.5">
        {url ? (
          <button onClick={() => start(["add", nameFromUrl(url), url])} className="flex h-10 w-full items-center gap-3 rounded-xl bg-default-100 px-3 text-left">
            <Plus className="size-3.5 text-primary" />
            <span className="w-32 shrink-0 font-mono text-[12.5px]">{nameFromUrl(url)}</span>
            <span className="truncate text-[12px] text-default-500">{url}</span>
          </button>
        ) : (
          found.map((a, i) => (
            <button
              key={a.name}
              onClick={() => pick(a)}
              onMouseMove={() => sel !== i && setSel(i)}
              className={cn("flex h-10 w-full items-center gap-3 rounded-xl px-3 text-left transition-colors duration-100", sel === i && "bg-default-100 dark:bg-default-200/60")}
            >
              {a.added ? <Check className="size-3.5 shrink-0 text-success" /> : <Plus className={cn("size-3.5 shrink-0 transition-colors", sel === i ? "text-primary" : "text-default-300")} />}
              <span className="w-32 shrink-0 truncate font-mono text-[12.5px]">{a.name}</span>
              <span className="min-w-0 flex-1 truncate text-[12px] text-default-500">{a.about}</span>
              {a.added && <span className={cn("shrink-0 text-[11.5px] text-default-400", sel === i && "text-primary")}>+ another account</span>}
            </button>
          ))
        )}
        {catalog && !url && found.length === 0 && <div className="px-3 py-6 text-center text-default-500">No built-in app matches. Paste its MCP address instead.</div>}
      </div>
      <div className="flex items-center gap-3 border-t border-divider px-5 py-2.5 font-mono text-[11px] text-default-400">
        <span><kbd>↑↓</kbd> move</span><span><kbd>↵</kbd> add</span><span><kbd>esc</kbd> close</span>
      </div>
    </div>
  );
}
