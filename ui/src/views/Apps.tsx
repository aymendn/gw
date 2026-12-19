import { useEffect, useRef, useState } from "react";
import { ArrowRight, ChevronRight, Plus } from "lucide-react";
import { plural, useApi, type AppRow, type CatalogApp, type State } from "@/api";
import { go, pinHeading, scrollMainTop } from "@/router";
import { useRun } from "@/run";
import { cn } from "@/lib/utils";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Dialog } from "@/components/ui/dialog";
import { SearchInput } from "@/components/ui/input";
import { Segmented } from "@/components/ui/segmented";
import { Empty, Skeleton } from "@/components/ui/section";
import AppIcon from "@/components/AppIcon";
import { SplitWorkspace } from "@/components/SplitWorkspace";
import AppDialog from "./AppDialog";
import AddDialog, { Custom } from "./AddDialog";
import { Categories, Reconnect, SetupSteps, Status } from "./Shared";
import { connections, matchesDiscover, sources, type Connection, type Source } from "./discover";

type AppsView = "connected" | "discover" | "custom";

export default function Apps({ state, route }: { state?: State; route: string[] }) {
  const { data: catalog, error } = useApi<CatalogApp[]>("/catalog");
  const run = useRun();
  const heading = useRef<HTMLDivElement>(null);
  const [view, setView] = useState<AppsView>("connected");
  const [query, search] = useState("");
  const [category, filter] = useState("All");
  const [source, setSource] = useState<Source | null>(null);
  const [connection, setConnection] = useState<Connection | null>(null);
  const [setup, showSetup] = useState<CatalogApp | null>(null);

  const resetFilters = () => {
    search("");
    filter("All");
    setSource(null);
    setConnection(null);
  };

  const adding = route[0] === "add";
  const openId = !adding && route[0] ? route[0] : null;

  const groups = new Map<string, AppRow[]>();
  const apps = state?.apps ?? [];
  for (const a of apps) {
    if (!groups.has(a.app)) groups.set(a.app, []);
    groups.get(a.app)!.push(a);
  }

  const matches = (...values: unknown[]) => values.join(" ").toLowerCase().includes(query.trim().toLowerCase());
  const connected = [...groups.values()].filter((rows) =>
    rows.some((a) =>
      matches(a.title, a.app, a.id, a.about, a.alias, a.identity, a.community && "community " + a.community),
    ),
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

  const connect = (a: CatalogApp) => (a.added ? go("apps/add/" + a.name) : run(["add", a.name]));
  const pick = (a: CatalogApp) => (a.setup.length ? showSetup(a) : connect(a));

  useEffect(() => {
    const key = (e: KeyboardEvent) => {
      if (
        e.defaultPrevented ||
        document.querySelector('[role="dialog"], [role="menu"], [role="listbox"]') ||
        adding ||
        e.metaKey ||
        e.ctrlKey ||
        e.altKey ||
        (e.target as HTMLElement).closest("input,textarea,select,[contenteditable],.cm-editor")
      )
        return;
      if (e.key === "a" && !openId) {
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
  }, [adding, openId]);

  return (
    <>
      <SplitWorkspace
        open={Boolean(openId)}
        detailKey={openId}
        detailLabel="App details"
        onClose={() => go("apps")}
        detail={openId ? <AppDialog id={openId} state={state} onClose={() => go("apps")} /> : null}
        master={(compact) => (
          <div className={cn(compact ? "space-y-4" : "space-y-6")}>
            <div ref={heading} className="flex flex-wrap items-start justify-between gap-3">
              <div className="min-w-0">
                <h1 className={cn("font-semibold tracking-tight", compact ? "text-[19px]" : "text-[22px]")}>
                  Apps
                </h1>
                {!compact && (
                  <p className="mt-1 text-[13.5px] text-default-500">
                    Manage connected apps, accounts and plugins
                  </p>
                )}
              </div>
              <div className="line shrink-0">
                {!compact && (
                  <Button
                    variant="bordered"
                    onClick={() => {
                      resetFilters();
                      setView("discover");
                      scrollMainTop();
                    }}
                  >
                    Browse directory
                  </Button>
                )}
                <Button variant="solid" size="sm" onClick={() => go("apps/add")}>
                  <Plus className="size-3.5" />
                  <span>{compact ? "Add" : "Add app"}</span>
                </Button>
              </div>
            </div>

            <div
              className={cn(
                "sticky top-0 z-10 flex flex-wrap items-center justify-between gap-2.5 bg-background/95 py-2 backdrop-blur-md",
                compact && "flex-col items-stretch",
              )}
            >
              <Segmented
                id="apps-view"
                aria-label="Apps views"
                size={compact ? "sm" : "default"}
                value={view}
                onChange={(next) => {
                  scrollMainTop();
                  setView(next);
                  resetFilters();
                }}
                options={[
                  { value: "connected", label: "Connected", count: groups.size },
                  { value: "discover", label: "Discover", count: catalog?.length },
                  { value: "custom", label: compact ? "Custom" : "Custom & Plugins", shortLabel: "Custom" },
                ]}
              />
              {view !== "custom" && (
                <SearchInput
                  value={query}
                  onChange={(val) => {
                    search(val);
                    pinHeading(heading.current);
                  }}
                  placeholder="Search apps"
                  ariaLabel="Search apps"
                  className={cn(compact ? "w-full" : "sm:max-w-60")}
                />
              )}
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
                  <strong className="font-medium">{a.alias || a.id}</strong>
                  <span className="min-w-32 flex-1 break-words text-[13px]">{a.auth_warning || a.problem}</span>
                  <Reconnect app={a} />
                </div>
              ))}

            {view === "connected" ? (
              <>
                {!state ? (
                  <Skeleton rows={4} />
                ) : !connected.length ? (
                  <Empty>
                    <p>{apps.length ? "No matching accounts." : "Connect your first app to get started."}</p>
                    {!apps.length && (
                      <div className="mt-4">
                        <Button variant="solid" onClick={() => go("apps/add")}>
                          <Plus className="size-4" /> Add app
                        </Button>
                      </div>
                    )}
                  </Empty>
                ) : (
                  <div className="space-y-1">
                    {connected.map((rows) => {
                      const isSelected = Boolean(openId && rows.some((r) => r.id === openId));
                      return <ConnectedRow key={rows[0].app} rows={rows} selected={isSelected} compact={compact} />;
                    })}
                  </div>
                )}

                {!!preview?.length && !query && (
                  <section className="pt-3">
                    <div className="line mb-3 justify-between">
                      <h2>Discover more apps</h2>
                      <Button
                        variant="light"
                        size="sm"
                        onClick={() => {
                          setView("discover");
                          scrollMainTop();
                        }}
                      >
                        Browse all <ArrowRight className="size-3.5" />
                      </Button>
                    </div>
                    <div
                      className={cn(
                        "grid gap-2",
                        compact ? "grid-cols-1" : "grid-cols-1 min-[520px]:grid-cols-2 min-[800px]:grid-cols-3",
                      )}
                    >
                      {preview.map((a) => (
                        <button
                          key={a.name}
                          className="group line h-16 min-w-0 rounded-2xl border border-divider bg-content1 px-3 py-2 text-left transition-colors hover:bg-default-100/75"
                          onClick={() => pick(a)}
                        >
                          <AppIcon small name={a.name} />
                          <span className="flex min-w-0 flex-1 flex-col items-start gap-0.5">
                            <span className="block truncate text-[13.5px] font-medium">{a.title}</span>
                            {a.community && <Badge tone="warning">Community</Badge>}
                          </span>
                          <Plus className="size-4 shrink-0 text-default-400 transition-colors group-hover:text-foreground" />
                        </button>
                      ))}
                    </div>
                  </section>
                )}
              </>
            ) : view === "discover" ? (
              <>
                <div className="space-y-2.5">
                  <Categories value={category} onChange={filter} />
                  <div className="flex flex-wrap items-center gap-x-5 gap-y-2">
                    <div className="filters items-center" role="group" aria-label="Source">
                      <span className="mr-1 text-xs text-default-400">Source</span>
                      {sources.map((item) => (
                        <button
                          key={item}
                          aria-pressed={source === item}
                          onClick={() => setSource(source === item ? null : item)}
                        >
                          {item}
                        </button>
                      ))}
                    </div>
                    <div className="filters items-center" role="group" aria-label="Connection">
                      <span className="mr-1 text-xs text-default-400">Connection</span>
                      {connections.map((item) => (
                        <button
                          key={item}
                          aria-pressed={connection === item}
                          onClick={() => setConnection(connection === item ? null : item)}
                        >
                          {item}
                        </button>
                      ))}
                    </div>
                    {found && (
                      <div className="ml-auto flex items-center gap-3 text-xs text-default-400">
                        <span role="status" className="tabular-nums">
                          {plural(found.length, "app")}
                        </span>
                        {(query || category !== "All" || source || connection) && (
                          <button className="font-medium text-primary hover:underline" onClick={resetFilters}>
                            Clear all
                          </button>
                        )}
                      </div>
                    )}
                  </div>
                </div>
                {error ? (
                  <p role="alert" className="notice">
                    {error.message}
                  </p>
                ) : !found ? (
                  <Skeleton rows={3} />
                ) : !found.length ? (
                  <Empty>No apps match these filters.</Empty>
                ) : (
                  <div className="overflow-hidden rounded-2xl border border-divider bg-content1 divide-y divide-divider">
                    {found.map((a) => (
                      <article
                        className={cn(
                          "grid items-center gap-x-3.5 gap-y-1.5 px-4 py-4",
                          compact
                            ? "grid-cols-[auto_minmax(0,1fr)]"
                            : "grid-cols-[auto_minmax(0,1fr)] sm:grid-cols-[auto_minmax(0,1fr)_auto]",
                        )}
                        key={a.name}
                      >
                        <div className="row-span-3 self-start pt-0.5">
                          <AppIcon name={a.name} />
                        </div>
                        <div className="line flex-wrap">
                          <h2 className="text-[14px] font-semibold">{a.title}</h2>
                          {a.community && <Badge tone="warning">Community</Badge>}
                        </div>
                        <p className="muted col-start-2 line-clamp-2" title={a.about}>
                          {a.about}
                        </p>
                        <div className="line col-start-2 flex-wrap pt-0.5">
                          <Badge>{{ oauth: "OAuth", key: "API key", local: "Local" }[a.auth_kind]}</Badge>
                          {a.credential && <Badge>{a.credential}</Badge>}
                          {a.skills_count > 0 && <Badge>{plural(a.skills_count, "skill")}</Badge>}
                        </div>
                        <Button
                          className={cn(
                            "col-start-2 mt-2 justify-self-start",
                            !compact && "sm:col-start-3 sm:row-span-3 sm:row-start-1 sm:mt-0",
                          )}
                          variant="bordered"
                          onClick={() => pick(a)}
                        >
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
          </div>
        )}
      />

      <Dialog open={!!setup} onClose={() => showSetup(null)} title={setup?.title ?? "Setup"}>
        {setup && (
          <div className="space-y-5 p-6">
            <div className="line pr-8">
              <AppIcon name={setup.name} />
              <h2>Set up {setup.title}</h2>
            </div>
            <SetupSteps setup={setup} />
            <Button
              variant="solid"
              size="md"
              onClick={() => {
                showSetup(null);
                connect(setup);
              }}
            >
              {setup.added ? "Add another account" : "Connect"}
            </Button>
          </div>
        )}
      </Dialog>

      <Dialog wide open={adding} onClose={() => go("apps", true)} title="Add an app">
        <AddDialog preset={route[1] ?? null} onClose={() => go("apps", true)} />
      </Dialog>
    </>
  );
}

function ConnectedRow({
  rows,
  selected,
  compact,
}: {
  rows: AppRow[];
  selected: boolean;
  compact: boolean;
}) {
  const a = rows.find((r) => r.default) ?? rows[0];
  const hasIssue = rows.some((row) => row.problem || !row.enabled || row.auth_warning);
  return (
    <button
      data-account
      aria-current={selected ? "true" : undefined}
      onClick={() => go("apps/" + a.id)}
      className={cn(
        "group relative flex w-full items-center gap-3 rounded-2xl px-3.5 py-3 text-left transition-all duration-150",
        selected
          ? "bg-default-100 shadow-raised dark:bg-default-200/75"
          : "hover:bg-default-100/65 dark:hover:bg-default-100/70",
      )}
    >
      <AppIcon name={a.app} url={a.icon_url} />
      <span className="min-w-0 flex-1">
        <span className="flex items-center gap-2">
          <span className="truncate text-[14px] font-medium">{a.title || a.app}</span>
          {!compact && a.community && <Badge tone="warning">Community</Badge>}
        </span>
        <span className="muted mt-0.5 block truncate text-[12.5px]">
          {compact
            ? `${plural(rows.length, "account")} · ${a.tools === null ? "Not indexed" : plural(a.tools, "tool")}`
            : a.about ||
              `${plural(rows.length, "account")} · ${a.tools === null ? "Tools not indexed" : plural(a.tools, "tool")}`}
        </span>
      </span>
      {!compact && (
        <span className="hidden text-xs text-default-400 tabular-nums sm:block">{plural(rows.length, "account")}</span>
      )}
      {hasIssue && <Status rows={rows} />}
      <ChevronRight
        className={cn(
          "size-4 shrink-0 transition-transform",
          selected
            ? "translate-x-0.5 text-foreground"
            : "text-default-400 group-hover:translate-x-0.5 group-hover:text-foreground",
        )}
      />
    </button>
  );
}
