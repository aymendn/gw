import { useEffect, useRef, useState } from "react";
import { ChevronRight, Plus, Search, ArrowRight } from "lucide-react";
import { plural, useApi, type AppRow, type State, type CatalogApp } from "@/api";
import { go } from "@/router";
import { useRun } from "@/run";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Dialog } from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import { Empty, Skeleton } from "@/components/ui/section";
import AppIcon from "@/components/AppIcon";
import AppDialog from "./AppDialog";
import AddDialog, { Custom } from "./AddDialog";
import { Categories, Reconnect, Status, SetupSteps } from "./Shared";
import { connections, matchesDiscover, sources, type Connection, type Source } from "./discover";

export default function Apps({ state, route }: { state?: State; route: string[] }) {
  const { data: catalog, error } = useApi<CatalogApp[]>("/catalog");
  const run = useRun();
  const heading = useRef<HTMLDivElement>(null);
  const [view, set] = useState(0),
    [query, search] = useState(""),
    [category, filter] = useState("All");
  const [source, setSource] = useState<Source | null>(null);
  const [connection, setConnection] = useState<Connection | null>(null);
  const resetFilters = () => {
    search("");
    filter("All");
    setSource(null);
    setConnection(null);
  };
  const adding = route[0] === "add",
    open = !adding && route[0];
  const groups = new Map<string, AppRow[]>();
  const apps = state?.apps ?? [];
  for (const a of apps) {
    if (!groups.has(a.app)) groups.set(a.app, []);
    groups.get(a.app)!.push(a);
  }
  const matches = (...values: unknown[]) => values.join(" ").toLowerCase().includes(query.trim().toLowerCase());
  const connected = [...groups.values()].filter((rows) =>
    rows.some((a) => matches(a.title, a.app, a.id, a.about, a.alias, a.identity, a.community && "community " + a.community)),
  );
  const found = catalog?.filter(
    (a) =>
      (category === "All" || category === a.category) &&
      matchesDiscover(a, source, connection) &&
      matches(a.title, a.name, a.tags, a.about, a.auth_kind, a.credential, a.community && "community " + a.community),
  );
  const popular = ["github", "slack", "gmail", "notion", "linear", "drive", "figma", "calendar"];
  const preview = catalog
    ?.filter((a) => !a.added)
    .sort(
      (a, b) =>
        (popular.includes(a.name) ? popular.indexOf(a.name) : 99) -
        (popular.includes(b.name) ? popular.indexOf(b.name) : 99),
    )
    .slice(0, 6);
  const [setup, showSetup] = useState<CatalogApp | null>(null);
  const pick = (a: CatalogApp) => a.setup.length ? showSetup(a) : connect(a);
  const connect = (a: CatalogApp) => (a.added ? go("apps/add/" + a.name) : run(["add", a.name]));
  useEffect(() => {
    const key = (e: KeyboardEvent) => {
      if (
        e.defaultPrevented ||
        document.querySelector('[role="dialog"], [role="menu"], [role="listbox"]') ||
        route.length ||
        e.metaKey ||
        e.ctrlKey ||
        e.altKey ||
        (e.target as HTMLElement).closest("input,textarea,select,[contenteditable]")
      )
        return;
      if (e.key === "a") {
        e.preventDefault();
        go("apps/add");
      }
      if (!["ArrowDown", "ArrowUp", "j", "k"].includes(e.key)) return;
      const rows = Array.from(document.querySelectorAll<HTMLElement>("[data-account]"));
      if (!rows.length) return;
      const i = rows.indexOf(document.activeElement as HTMLElement);
      e.preventDefault();
      rows[Math.max(0, Math.min(rows.length - 1, i + (["j", "ArrowDown"].includes(e.key) ? 1 : -1)))]?.focus();
    };
    addEventListener("keydown", key);
    return () => removeEventListener("keydown", key);
  }, [route.length]);
  if (open) return <AppDialog id={open} state={state} />;
  return (
    <div className="space-y-8">
      <div ref={heading} className="flex flex-wrap items-start justify-between gap-4">
        <div>
          <h1 className="text-2xl font-medium tracking-tight">Apps</h1>
          <p className="mt-1 text-default-500">Manage connected apps, accounts and plugins</p>
        </div>
        <div className="line">
          <Button variant="bordered" onClick={() => { resetFilters(); set(1); window.scrollTo(0, 0); }}>Browse directory</Button>
          <Button variant="solid" onClick={() => go("apps/add")}><Plus /> Add app</Button>
        </div>
      </div>
      <div className="line sticky top-0 z-10 flex-wrap justify-between bg-background py-2">
        <div className="segments">
          {["Connected", "Discover", "Custom & Plugins"].map((v, i) => (
            <button
              key={v}
              className="max-sm:px-2 max-sm:text-xs"
              aria-pressed={view === i}
              onClick={() => {
                window.scrollTo(0, 0);
                set(i);
                resetFilters();
              }}
            >
              {v} <span className="ml-1 text-default-500">{[groups.size, catalog?.length][i]}</span>
            </button>
          ))}
        </div>
        <div className="line max-sm:w-full max-sm:empty:hidden">
          {view !== 2 && (
            <label className="relative flex-1">
              <Search className="absolute left-3 top-2.5 size-4 text-default-500" />
              <Input
                placeholder="Search apps"
                aria-label="Search apps" className="pl-9 sm:w-60"
                value={query}
                onChange={(e) => {
                  search(e.target.value);
                  // Keep the pinned search box still and show the start of the filtered list.
                  const edge = heading.current?.getBoundingClientRect().bottom;
                  if (edge !== undefined && heading.current) {
                    const top = edge + parseFloat(getComputedStyle(heading.current).marginBottom);
                    if (top < 0) window.scrollBy(0, top);
                  }
                }}
              />
            </label>
          )}
        </div>
      </div>
      {state?.notices.map((n) => (
        <div key={n} className="notice">
          {n}
        </div>
      ))}
      {apps
        .filter((a) => a.problem || a.auth_warning)
        .map((a) => (
          <div className="notice" key={a.id}>
            <AppIcon small name={a.app} url={a.icon_url} />
            <strong>{a.alias || a.id}</strong>
            <span className="min-w-40 flex-1 break-words">{a.auth_warning || a.problem}</span>
            <Reconnect app={a} />
          </div>
        ))}
      {view === 0 ? (
        <>
          {!state ? (
            <Skeleton rows={4} />
          ) : !connected.length ? (
            <Empty>{apps.length ? "No matching accounts." : "Connect your first app to get started."}</Empty>
          ) : (
            <div>
              {connected.map((rows) => (
                <Connected key={rows[0].app} rows={rows} />
              ))}
            </div>
          )}
          {!!preview?.length && !query && (
            <section className="pt-4">
              <div className="line mb-4 justify-between">
                <h2>Discover more apps</h2>
                <Button variant="light" onClick={() => { set(1); window.scrollTo(0, 0); }}>
                  Browse all <ArrowRight />
                </Button>
              </div>
              <div className="grid grid-cols-2 gap-2 sm:grid-cols-3">
                {preview.map((a) => (
                  <button key={a.name} className="line min-w-0 rounded-[10px] border border-divider p-3 hover:bg-default-100" onClick={() => pick(a)}>
                    <AppIcon small name={a.name} />
                    <span className="min-w-0 text-left">
                      <span className="block truncate text-[14px] font-medium">{a.title}</span>
                      {a.community && <Badge tone="warning">Community</Badge>}
                    </span>
                    <Plus className="ml-auto size-4 shrink-0 text-default-500" />
                  </button>
                ))}
              </div>
            </section>
          )}
        </>
      ) : view === 1 ? (
        <>
          <div className="space-y-2">
            <Categories value={category} onChange={filter} />
            <div className="flex flex-wrap items-center gap-x-5 gap-y-2">
              <div className="filters items-center" role="group" aria-label="Source">
                <span className="mr-1 text-xs text-default-500">Source</span>
                {sources.map((item) => (
                  <button key={item} aria-pressed={source === item}
                    onClick={() => setSource(source === item ? null : item)}>
                    {item}
                  </button>
                ))}
              </div>
              <div className="filters items-center" role="group" aria-label="Connection">
                <span className="mr-1 text-xs text-default-500">Connection</span>
                {connections.map((item) => (
                  <button key={item} aria-pressed={connection === item}
                    onClick={() => setConnection(connection === item ? null : item)}>
                    {item}
                  </button>
                ))}
              </div>
              {found && (
                <div className="ml-auto flex items-center gap-3 text-xs text-default-500">
                  <span role="status">{plural(found.length, "app")}</span>
                  {(query || category !== "All" || source || connection) && (
                    <button className="text-primary hover:underline" onClick={resetFilters}>Clear all</button>
                  )}
                </div>
              )}
            </div>
          </div>
          {error ? (
            <p role="alert">{error.message}</p>
          ) : !found ? (
            <Skeleton rows={3} />
          ) : !found.length ? (
            <Empty>No apps match these filters.</Empty>
          ) : (
            <div className="divide-y divide-divider border-t border-divider">
              {found.map((a) => (
                <article className="grid grid-cols-[auto_minmax(0,1fr)] items-center gap-x-3 gap-y-1 py-4 sm:grid-cols-[auto_minmax(0,1fr)_auto]" key={a.name}>
                  <div className="row-span-3 self-start"><AppIcon name={a.name} /></div>
                  <div className="line flex-wrap">
                    <h2 className="text-[14px]">{a.title}</h2>
                    {a.community && <Badge tone="warning">Community</Badge>}
                  </div>
                  <p className="muted col-start-2 line-clamp-2" title={a.about}>
                    {a.about}
                  </p>
                  <div className="line col-start-2 flex-wrap">
                    <Badge>{{ oauth: "OAuth", key: "API key", local: "Local" }[a.auth_kind]}</Badge>
                    {a.credential && <Badge>{a.credential}</Badge>}
                    {a.skills_count > 0 && <Badge>{plural(a.skills_count, "skill")}</Badge>}
                  </div>
                  <Button className="col-start-2 mt-2 justify-self-start sm:col-start-3 sm:row-span-3 sm:row-start-1 sm:mt-0" variant="bordered" onClick={() => pick(a)}>
                    {a.setup.length ? "View setup" : a.added ? "Add account" : "Connect"}
                  </Button>
                </article>
              ))}
            </div>
          )}
        </>
      ) : (
        <Custom />
      )}
      <Dialog open={!!setup} onClose={() => showSetup(null)} title={setup?.title ?? "Setup"}>
        {setup && (
          <div className="space-y-5 p-6">
            <div className="line pr-8">
              <AppIcon name={setup.name} />
              <h2>Set up {setup.title}</h2>
            </div>
            <SetupSteps setup={setup} />
            <Button onClick={() => { showSetup(null); connect(setup); }}>
              {setup.added ? "Add another account" : "Connect"}
            </Button>
          </div>
        )}
      </Dialog>
      <Dialog wide open={adding} onClose={() => go("apps", true)} title="Add an app">
        <AddDialog preset={route[1] ?? null} onClose={() => go("apps", true)} />
      </Dialog>
    </div>
  );
}
function Connected({ rows }: { rows: AppRow[] }) {
  const a = rows.find((r) => r.default) ?? rows[0];
  return (
    <button data-account onClick={() => go("apps/" + a.id)}
      className="group flex w-full items-center gap-3 border-b border-divider py-4 last:border-0 text-left transition-colors hover:bg-default-100/50">
      <AppIcon name={a.app} url={a.icon_url} />
      <span className="min-w-0 flex-1">
        <span className="block truncate text-[14px] font-medium">{a.title || a.app}</span>
        <span className="muted mt-1 block truncate">{a.about || `${plural(rows.length, "account")} · ${a.tools === null ? "Tools not indexed" : plural(a.tools, "tool")}`}</span>
      </span>
      <span className="hidden text-xs text-default-500 sm:block">{plural(rows.length, "account")}</span>
      {a.community && <Badge tone="warning">Community</Badge>}
      {rows.some(row => row.problem || !row.enabled || row.auth_warning) && <Status rows={rows} />}
      <ChevronRight className="size-4 shrink-0 text-default-400 group-hover:text-foreground" />
    </button>
  );
}
