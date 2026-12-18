import { useEffect, useState } from "react";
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
import { Categories, Reconnect, Status } from "./Shared";

export default function Apps({ state, route }: { state?: State; route: string[] }) {
  const { data: catalog, error } = useApi<CatalogApp[]>("/catalog");
  const run = useRun();
  const [view, set] = useState(0),
    [query, search] = useState(""),
    [category, filter] = useState("All");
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
    rows.some((a) => matches(a.title, a.app, a.id, a.about, a.alias, a.identity)),
  );
  const found = catalog?.filter(
    (a) => (category === "All" || category === a.category) && matches(a.title, a.name, a.tags, a.about),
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
  const pick = (a: CatalogApp) => (a.added ? go("apps/add/" + a.name) : run(["add", a.name]));
  useEffect(() => {
    const key = (e: KeyboardEvent) => {
      if (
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
  return (
    <div className="space-y-5">
      <div className="line flex-wrap justify-between">
        <div className="segments">
          {["Connected", "Discover", "Custom & Plugins"].map((v, i) => (
            <button
              key={v}
              className="max-sm:px-2 max-sm:text-xs"
              aria-pressed={view === i}
              onClick={() => {
                set(i);
                search("");
                filter("All");
              }}
            >
              {v} <span className="ml-1 text-default-500">{[groups.size, catalog?.length][i]}</span>
            </button>
          ))}
        </div>
        <div className="line max-sm:w-full">
          {view !== 2 && (
            <label className="relative flex-1">
              <Search className="absolute left-3 top-2.5 size-4 text-default-500" />
              <Input
                placeholder="Search apps"
                className="bg-content1 pl-9 shadow-card"
                value={query}
                onChange={(e) => search(e.target.value)}
              />
            </label>
          )}
          <Button variant="solid" size="md" onClick={() => go("apps/add")}>
            <Plus />
            Add app <kbd className="ml-2 opacity-60">a</kbd>
          </Button>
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
            <div className="border-t border-divider">
              {connected.map((rows) => (
                <Connected key={rows[0].app} rows={rows} />
              ))}
            </div>
          )}
          {!!preview?.length && !query && (
            <section className="pt-4">
              <div className="line mb-4 justify-between">
                <h2>Discover more apps</h2>
                <Button variant="light" onClick={() => set(1)}>
                  Browse all <ArrowRight />
                </Button>
              </div>
              <div className="grid grid-cols-2 gap-3 sm:grid-cols-3 lg:grid-cols-6">
                {preview.map((a) => (
                  <button key={a.name} className="line panel p-3 hover:bg-default-100" onClick={() => pick(a)}>
                    <AppIcon small name={a.name} />
                    <span className="truncate text-sm font-medium">{a.title}</span>
                    <Plus className="ml-auto size-4 shrink-0 text-default-500" />
                  </button>
                ))}
              </div>
            </section>
          )}
        </>
      ) : view === 1 ? (
        <>
          <Categories value={category} onChange={filter} />
          {error ? (
            <p role="alert">{error.message}</p>
          ) : !found ? (
            <Skeleton rows={3} />
          ) : !found.length ? (
            <Empty>No apps match these filters.</Empty>
          ) : (
            <div className="grid gap-4 sm:grid-cols-2 lg:grid-cols-3">
              {found.map((a) => (
                <article className="panel flex flex-col gap-3" key={a.name}>
                  <div className="line">
                    <AppIcon name={a.name} />
                    <h2>{a.title}</h2>
                  </div>
                  <p className="muted line-clamp-2" title={a.about}>
                    {a.about}
                  </p>
                  <div className="line mt-auto flex-wrap">
                    <Badge>{{ oauth: "1-click OAuth", key: "API key", local: "Local" }[a.auth_kind]}</Badge>
                    {a.skills_count > 0 && <Badge>{plural(a.skills_count, "skill")}</Badge>}
                  </div>
                  <Button size="md" variant="bordered" onClick={() => pick(a)}>
                    {a.added ? "Connected · + Account" : "Connect"}
                  </Button>
                </article>
              ))}
            </div>
          )}
        </>
      ) : (
        <Custom />
      )}
      <Dialog open={!!open} onClose={() => go("apps")} title={open || "App"} wide>
        {open && <AppDialog id={open} state={state} />}
      </Dialog>
      <Dialog open={adding} onClose={() => go("apps")} title="Add an app">
        <AddDialog preset={route[1] ?? null} />
      </Dialog>
    </div>
  );
}
function Connected({ rows }: { rows: AppRow[] }) {
  const a = rows.find((r) => r.default) ?? rows[0];
  return (
    <button data-account onClick={() => go("apps/" + a.id)}
      className="group flex w-full items-center gap-4 border-b border-divider py-4 text-left transition-colors hover:bg-default-100/50">
      <AppIcon name={a.app} url={a.icon_url} />
      <span className="min-w-0 flex-1">
        <span className="block truncate text-sm font-medium">{a.title || a.app}</span>
        <span className="muted block truncate">{a.about || `${plural(rows.length, "account")} · ${a.tools === null ? "Tools not indexed" : plural(a.tools, "tool")}`}</span>
      </span>
      <span className="hidden text-xs text-default-500 sm:block">{plural(rows.length, "account")}</span>
      <Status rows={rows} />
      <ChevronRight className="size-4 shrink-0 text-default-400 group-hover:text-foreground" />
    </button>
  );
}
