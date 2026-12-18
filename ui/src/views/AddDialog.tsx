import { useMemo, useState } from "react";
import { ArrowLeft, Plus, Search } from "lucide-react";
import AppIcon from "@/components/AppIcon";
import { Badge } from "@/components/ui/badge";
import { Categories, Snippet, SetupSteps } from "./Shared";
import { ImportServer } from "./Agents";
import { post, refreshAll, type DuplicateMcp, useApi, type CatalogApp } from "@/api";
import { useRun } from "@/run";
import { go } from "@/router";
import { cn } from "@/lib/utils";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";

function nameFromUrl(url: string): string {
  try {
    const parts = new URL(url).hostname
      .split(".")
      .filter(
        (p) => !["www", "mcp", "api", "com", "co", "io", "dev", "app", "ai", "org", "net", "uk"].includes(p),
      );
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

  const [category, filter] = useState("All");
  const repo = /^(https:\/\/github\.com\/)?[\w.-]+\/[\w.-]+\/?$/i.test(q.trim());
  const url = !repo && /^https:\/\/\S+$/.test(q.trim()) ? q.trim() : null;
  const found = useMemo(() => {
    const words = q.toLowerCase().split(/\s+/).filter(Boolean);
    const text = q.trim().toLowerCase();
    // Its own name first, then its title, then anything that mentions it.
    const rank = (a: CatalogApp) =>
      a.name === text
        ? 0
        : a.name.startsWith(text)
          ? 1
          : `${a.name} ${a.title}`.toLowerCase().includes(text)
            ? 2
            : 3;
    return (catalog ?? [])
      .filter(
        (a) =>
          (category === "All" || category === a.category) &&
          words.every((w) => `${a.name} ${a.title} ${a.about} ${a.tags} ${a.community ? "community " + a.community : ""}`.toLowerCase().includes(w)),
      )
      .sort((a, b) => rank(a) - rank(b) || Number(a.added) - Number(b.added));
  }, [catalog, q, category]);

  const start = (args: string[]) => {
    run(args);
    go("apps");
  };
  const [review, setReview] = useState<CatalogApp | null>(null);
  const pick = (a: CatalogApp) => {
    if (a.added) setAnother(a.name);
    else if (a.setup.length) setReview(a);
    else start(["add", a.name]);
  };

  if (review) {
    return (
      <div className="space-y-5 p-6">
        <div className="line pr-8">
          <Button variant="light" size="icon" onClick={() => setReview(null)} aria-label="Back">
            <ArrowLeft />
          </Button>
          <h2>Set up {review.title}</h2>
        </div>
        <SetupSteps setup={review} />
        <Button onClick={() => start(["add", review.name])}>Connect</Button>
      </div>
    );
  }

  if (another) {
    const app = catalog?.find((a) => a.name === another);
    const name = label.trim().toLowerCase();
    return (
      <form
        key="account"
        className="animate-view"
        onSubmit={(e) => {
          e.preventDefault();
          if (name) start(["add", another, "--account", name]);
        }}
      >
        <div className="flex items-center gap-2 px-5 pt-4 pr-14">
          {!preset && (
            <Button type="button" variant="light" size="icon" onClick={() => setAnother(null)} aria-label="back">
              <ArrowLeft />
            </Button>
          )}
          <AppIcon name={another} />
          <span className="text-[14px] font-semibold">Another {app?.title ?? another} account</span>
        </div>
        <div className="px-6 pt-4 pb-5">
          {app?.community && <div className="mb-4 space-y-3"><SetupSteps setup={app} /></div>}
          <div className="mb-1.5 text-[12.5px] font-medium">Name it</div>
          <Input
            autoFocus
            value={label}
            onChange={(e) => setLabel(e.target.value.replace(/[^\w-]/g, ""))}
            placeholder="work"
            className="font-mono text-[12.5px]"
          />
          <p className="mt-2 text-[12px] leading-relaxed text-default-500">
            It's added as{" "}
            <span className="font-mono text-foreground">
              {another}-{name || "work"}
            </span>
            , and agents can ask for it by that name. You'll sign in with the other account next, so check which
            one your browser picks.
          </p>
        </div>
        <div className="flex justify-end gap-2 border-t border-divider px-6 py-3.5">
          <Button type="button" variant="light" size="md" onClick={() => (preset ? go("apps") : setAnother(null))}>
            Cancel
          </Button>
          <Button type="submit" variant="solid" size="md" disabled={!name}>
            Add and sign in
          </Button>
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
          onChange={(e) => {
            setQ(e.target.value);
            setSel(0);
          }}
          onKeyDown={(e) => {
            if (e.key === "ArrowDown") {
              e.preventDefault();
              setSel((s) => Math.max(0, Math.min(found.length - 1, s + 1)));
            }
            if (e.key === "ArrowUp") {
              e.preventDefault();
              setSel((s) => Math.max(0, s - 1));
            }
            if (e.key === "Enter") {
              if (repo) return;
              if (url) start(["add", nameFromUrl(url), url]);
              else if (found[sel]) pick(found[sel]);
            }
          }}
          placeholder="Search apps, paste an MCP URL or owner/repo"
          className="h-13 min-w-0 flex-1 bg-transparent text-[13.5px] outline-none placeholder:text-default-400"
        />
      </div>
      {!url && !repo && (
        <div className="p-2">
          <Categories
            value={category}
            onChange={(c) => {
              filter(c);
              setSel(0);
            }}
          />
        </div>
      )}
      <div className="max-h-[min(420px,60vh)] overflow-y-auto p-1.5">
        {repo ? (
          <Plugin key={q} initial={q.trim()} />
        ) : url ? (
          <button
            onClick={() => start(["add", nameFromUrl(url), url])}
            className="flex h-13 w-full items-center gap-3 rounded-xl bg-default-100 px-3 text-left"
          >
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
              ref={(node) => {
                if (node && i === sel) node.scrollIntoView({ block: "nearest" });
              }}
              className={cn(
                "flex h-13 w-full items-center gap-3 rounded-xl px-3 text-left transition-colors duration-100",
                sel === i && "bg-default-100 dark:bg-default-200/60",
              )}
            >
              <AppIcon small name={a.name} />
              <span className="w-32 shrink-0 truncate font-medium">{a.title}</span>
              {a.community && <Badge tone="warning">Community</Badge>}
              <span className="min-w-0 flex-1 truncate text-[12px] text-default-500">{a.about}</span>
              {a.added && (
                <span className={cn("shrink-0 text-[11.5px] text-default-400", sel === i && "text-primary")}>
                  + another account
                </span>
              )}
            </button>
          ))
        )}
        {catalog && !repo && !url && found.length === 0 && (
          <div className="px-3 py-6 text-center text-default-500">
            No built-in app matches. Paste its MCP address instead.
          </div>
        )}
      </div>
      <div className="flex items-center gap-3 border-t border-divider px-5 py-2.5 font-mono text-[11px] text-default-400">
        <span>
          <kbd>↑↓</kbd> move
        </span>
        <span>
          <kbd>↵</kbd> add
        </span>
        <span>
          <kbd>esc</kbd> close
        </span>
      </div>
    </div>
  );
}

type PluginResult = { name: string; installed_skills: string[]; servers: Omit<DuplicateMcp, "source">[] };
function Plugin({ initial = "" }: { initial?: string }) {
  const [from, set] = useState(initial),
    [result, show] = useState<PluginResult>(),
    [error, fail] = useState(""),
    [busy, wait] = useState(false);
  return (
    <div className="space-y-3 p-2">
      <p className="muted">
        Install bundled skills from a trusted Codex or Claude plugin and review its MCP servers.
      </p>
      <form
        className="line"
        onSubmit={async (e) => {
          e.preventDefault();
          wait(true);
          fail("");
          show(undefined);
          try {
            show(await post<PluginResult>("/plugin/install", { from: from.trim() }));
            await refreshAll();
          } catch (e) {
            fail(String(e));
          } finally {
            wait(false);
          }
        }}
      >
        <Input
          placeholder="owner/repo or GitHub URL"
          value={from}
          onChange={(e) => {
            set(e.target.value);
            show(undefined);
          }}
        />
        <Button disabled={busy || !from.trim()} size="md" variant="solid">
          Install plugin
        </Button>
      </form>
      {error && <p role="alert">{error}</p>}
      {result && (
        <>
          <h2>{result.name}</h2>
          <p>
            {result.installed_skills.length
              ? "Installed skills · " + result.installed_skills.join(", ")
              : "No bundled skills installed."}
          </p>
          {result.servers.map((s) => (
            <ImportServer key={s.name} server={s} label="Add" />
          ))}
        </>
      )}
    </div>
  );
}
export function Custom() {
  const [mode, set] = useState(0),
    [url, address] = useState(""),
    [name, rename] = useState(""),
    [secret, key] = useState("");
  const run = useRun();
  const id = name || nameFromUrl(url);
  return (
    <section className="panel mx-auto max-w-3xl space-y-5">
      <div className="segments">
        {["Remote MCP URL", "Plugin repository", "Local stdio"].map((v, i) => (
          <button key={v} aria-pressed={mode === i} onClick={() => set(i)}>
            {v}
          </button>
        ))}
      </div>
      {mode === 1 ? (
        <Plugin />
      ) : mode === 2 ? (
        <>
          <p className="muted">
            Run local servers from your terminal. Replace the example with a package you trust.
          </p>
          <Snippet text="gw add NAME -- npx -y some-mcp-server" />
        </>
      ) : (
        <form
          className="space-y-4"
          onSubmit={(e) => {
            e.preventDefault();
            if (!secret) run(["add", id, url]);
          }}
        >
          <label className="block">
            Server address
            <Input
              required
              type="url"
              pattern="https://.+"
              value={url}
              placeholder="https://mcp.example.com/mcp"
              onChange={(e) => address(e.target.value.trim())}
            />
          </label>
          <label className="block">
            Name
            <Input required value={id} onChange={(e) => rename(e.target.value.replace(/[^\w-]/g, ""))} />
          </label>
          <label className="block">
            Bearer secret name · optional
            <Input
              placeholder="EXAMPLE_API_KEY"
              value={secret}
              onChange={(e) => key(e.target.value.replace(/[^\w.-]/g, ""))}
            />
          </label>
          {secret ? (
            <>
              <p className="muted">Run this in your terminal to enter the token privately.</p>
              {id && url.startsWith("https://") && (
                <Snippet text={"gw add " + id + " '" + url.replaceAll("'", "'\\''") + "' --bearer " + secret} />
              )}
            </>
          ) : (
            <Button size="md" variant="solid">
              Add server
            </Button>
          )}
        </form>
      )}
    </section>
  );
}
