import { DropdownMenu as Menu } from "radix-ui";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  ArrowUpRight,
  BookOpen,
  Check,
  ChevronRight,
  Download,
  Ellipsis,
  FileText,
  Layers,
  Plus,
  Search,
  Trash2,
} from "lucide-react";
import { api, del, plural, put, refreshAll, setCached, useApi, type SkillApp, type Skills as SkillsData } from "@/api";
import { useRun } from "@/run";
import { go } from "@/router";
import { cn } from "@/lib/utils";
import AppIcon from "@/components/AppIcon";
import { Code } from "@/components/code";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { ConfirmDialog, Dialog } from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import { Card, Empty, Skeleton } from "@/components/ui/section";
import { Select } from "@/components/ui/select";

type Pick = {
  name: string;
  shortName: string;
  kind: "notes" | "skill" | "offered";
  about?: string;
  appId?: string;
  appTitle?: string;
};

type ViewTab = "all" | "skills" | "notes" | "available";

const NEW_SKILL = (title: string) =>
  `---\ndescription: What it's for. Agents see only this line until they need it.\n---\n\n# ${title}\n\n`;

function findSkill(data: SkillsData, name: string): Pick | null {
  for (const a of data.apps) {
    const appTitle = a.title ?? a.app;
    if (a.app === name) {
      return { name, shortName: "Usage notes", kind: "notes", appId: a.app, appTitle };
    }
    const skill = a.skills.find((s) => s.name === name);
    if (skill) {
      return {
        name,
        shortName: skill.name.split("/").pop()!,
        kind: "skill",
        about: skill.about,
        appId: a.app,
        appTitle,
      };
    }
    const offered = a.offered.find((o) => o.name === name);
    if (offered) {
      return {
        name,
        shortName: offered.name.split("/").pop()!,
        kind: "offered",
        about: offered.about,
        appId: a.app,
        appTitle,
      };
    }
  }
  const general = data.general.find((s) => s.name === name);
  return general ? { name, shortName: general.name, kind: "skill", about: general.about } : null;
}

function normalizeSkillId(raw: string): string {
  return raw
    .trim()
    .toLowerCase()
    .replace(/\s+/g, "-")
    .replace(/[^a-z0-9_/-]/g, "")
    .replace(/\/+/g, "/")
    .replace(/^\/|\/$/g, "");
}

function matchesQuery(query: string, ...values: (string | null | undefined)[]): boolean {
  const words = query.trim().toLowerCase().split(/\s+/).filter(Boolean);
  if (!words.length) return true;
  const hay = values.filter(Boolean).join(" ").toLowerCase();
  return words.every((w) => hay.includes(w));
}

export default function Skills({ name }: { name: string | null }) {
  const { data } = useApi<SkillsData>("/skills");
  const [createOpen, setCreateOpen] = useState(false);
  const [createScope, setCreateScope] = useState("");

  const openCreate = (scope = "") => {
    setCreateScope(scope);
    setCreateOpen(true);
  };

  if (name) {
    return (
      <>
        <SkillDetail name={name} data={data} onNewSkill={openCreate} />
        <NewSkillDialog
          open={createOpen}
          initialScope={createScope}
          apps={data?.apps ?? []}
          onClose={() => setCreateOpen(false)}
        />
      </>
    );
  }

  return (
    <>
      <SkillsDirectory data={data} onNewSkill={openCreate} />
      <NewSkillDialog
        open={createOpen}
        initialScope={createScope}
        apps={data?.apps ?? []}
        onClose={() => setCreateOpen(false)}
      />
    </>
  );
}

function SkillsDirectory({
  data,
  onNewSkill,
}: {
  data?: SkillsData;
  onNewSkill: (scope?: string) => void;
}) {
  const run = useRun();
  const heading = useRef<HTMLDivElement>(null);
  const [tab, setTab] = useState<ViewTab>("all");
  const [query, setQuery] = useState("");
  const [appFilter, setAppFilter] = useState("all");

  const counts = useMemo(() => {
    if (!data) return null;
    const appSkills = data.apps.reduce((sum, a) => sum + a.skills.length + a.offered.length, 0);
    const skills = appSkills + data.general.length;
    const notes = data.apps.length;
    const missing = data.apps.reduce((sum, a) => sum + a.missing.length, 0);
    return { all: skills + notes + missing, skills, notes, missing };
  }, [data]);

  const activeTab: ViewTab = tab === "available" && !counts?.missing ? "all" : tab;

  const filterChoices = useMemo(() => {
    if (!data) return [];
    if (activeTab === "notes" || activeTab === "available") return [];
    const apps =
      activeTab === "skills"
        ? data.apps.filter((a) => a.skills.length > 0 || a.offered.length > 0)
        : data.apps;
    const items: [string, string][] = apps.map((a) => [a.app, a.title ?? a.app]);
    if (data.general.length > 0) items.push(["general", "General"]);
    return items.length > 1 ? items : [];
  }, [data, activeTab]);

  const effectiveAppFilter =
    appFilter === "all" || filterChoices.some(([id]) => id === appFilter) ? appFilter : "all";

  const filtered = useMemo(() => {
    if (!data) return null;
    const apps = data.apps
      .filter((a) => effectiveAppFilter === "all" || effectiveAppFilter === a.app)
      .map((a) => {
        const title = a.title ?? a.app;
        const includeNotes =
          (activeTab === "all" || activeTab === "notes") &&
          matchesQuery(query, title, a.app, "usage notes", "notes", "instructions", a.notes ? "configured" : "empty");
        const skills =
          activeTab === "all" || activeTab === "skills"
            ? a.skills.filter((s) => matchesQuery(query, title, a.app, s.name, s.about))
            : [];
        const offered =
          activeTab === "all" || activeTab === "skills"
            ? a.offered.filter((s) => matchesQuery(query, title, a.app, s.name, s.about, "built-in"))
            : [];
        const missing =
          activeTab === "all" || activeTab === "available"
            ? a.missing.filter((m) => matchesQuery(query, title, a.app, m, "maker", "available"))
            : [];
        return { app: a, title, includeNotes, skills, offered, missing };
      })
      .filter((g) => g.includeNotes || g.skills.length || g.offered.length || g.missing.length);

    const general =
      (activeTab === "all" || activeTab === "skills") &&
      (effectiveAppFilter === "all" || effectiveAppFilter === "general")
        ? data.general.filter((s) => matchesQuery(query, "general", s.name, s.about))
        : [];

    return { apps, general };
  }, [data, activeTab, effectiveAppFilter, query]);

  const allMissing = useMemo(
    () => (filtered ? filtered.apps.flatMap((g) => g.missing) : []),
    [filtered],
  );

  const tabs: [ViewTab, string, number | undefined][] = [
    ["all", "All", counts?.all],
    ["skills", "Skills", counts?.skills],
    ["notes", "App notes", counts?.notes],
    ...(counts?.missing ? ([["available", "Available", counts.missing]] as [ViewTab, string, number][]) : []),
  ];

  const hasFilters = Boolean(query.trim()) || effectiveAppFilter !== "all";
  const emptyResults = filtered && filtered.apps.length === 0 && filtered.general.length === 0;

  return (
    <div className="space-y-8">
      <div ref={heading} className="flex flex-wrap items-start justify-between gap-4">
        <div>
          <h1 className="text-2xl font-medium tracking-tight">Skills</h1>
          <p className="mt-1 text-default-500">Instructions and playbooks agents read before using your apps</p>
        </div>
        <div className="line">
          {activeTab === "available" && allMissing.length > 1 && (
            <Button
              variant="bordered"
              onClick={async () => {
                for (const m of allMissing) if (!(await run(["skills", "add", m])).ok) break;
              }}
            >
              <Download />
              Install all
            </Button>
          )}
          <Button
            variant="solid"
            onClick={() =>
              onNewSkill(effectiveAppFilter !== "all" && effectiveAppFilter !== "general" ? effectiveAppFilter : "")
            }
          >
            <Plus /> New skill
          </Button>
        </div>
      </div>

      <div className="line sticky top-0 z-10 flex-wrap justify-between bg-background py-2">
        <div className="segments">
          {tabs.map(([id, label, count]) => (
            <button
              key={id}
              className="max-sm:px-2 max-sm:text-xs"
              aria-pressed={activeTab === id}
              onClick={() => {
                window.scrollTo(0, 0);
                setTab(id);
                setAppFilter("all");
              }}
            >
              {label}
              {count !== undefined && <span className="ml-1 text-default-500">{count}</span>}
            </button>
          ))}
        </div>
        <div className="line max-sm:w-full">
          <label className="relative flex-1">
            <Search className="pointer-events-none absolute left-3 top-2.5 size-4 text-default-500" />
            <Input
              placeholder="Search skills"
              aria-label="Search skills"
              className="pl-9 sm:w-60"
              value={query}
              onChange={(e) => {
                setQuery(e.target.value);
                const edge = heading.current?.getBoundingClientRect().bottom;
                if (edge !== undefined && heading.current) {
                  const top = edge + parseFloat(getComputedStyle(heading.current).marginBottom);
                  if (top < 0) window.scrollBy(0, top);
                }
              }}
            />
          </label>
        </div>
      </div>

      {filterChoices.length > 0 && (
        <div className="filters" role="group" aria-label="Filter by app">
          <button aria-pressed={effectiveAppFilter === "all"} onClick={() => setAppFilter("all")}>
            All apps
          </button>
          {filterChoices.map(([id, label]) => (
            <button
              key={id}
              aria-pressed={effectiveAppFilter === id}
              onClick={() => setAppFilter(effectiveAppFilter === id ? "all" : id)}
            >
              {label}
            </button>
          ))}
        </div>
      )}

      {!filtered ? (
        <Skeleton rows={5} />
      ) : emptyResults ? (
        <Empty>
          <p>
            {hasFilters
              ? "No skills match your search."
              : activeTab === "skills"
                ? "No custom or installed skills yet."
                : activeTab === "notes"
                  ? "Connect an app to add usage notes for it."
                  : "No skills or app notes yet."}
          </p>
          <div className="mt-4 flex justify-center gap-2">
            {hasFilters ? (
              <Button
                variant="bordered"
                onClick={() => {
                  setQuery("");
                  setAppFilter("all");
                }}
              >
                Clear filters
              </Button>
            ) : activeTab === "notes" ? (
              <Button variant="bordered" onClick={() => go("apps/add")}>
                <Plus /> Add app
              </Button>
            ) : (
              <Button variant="solid" onClick={() => onNewSkill()}>
                <Plus /> Create your first skill
              </Button>
            )}
          </div>
        </Empty>
      ) : activeTab === "notes" ? (
        <div className="divide-y divide-divider border-t border-divider">
          {filtered.apps.map(({ app, title }) => (
            <button
              key={app.app}
              onClick={() => go(`skills/${app.app}`)}
              className="group flex w-full items-center gap-3 py-4 text-left transition-colors hover:bg-default-100/50"
            >
              <AppIcon name={app.app} />
              <span className="min-w-0 flex-1">
                <span className="block truncate text-[14px] font-medium">{title}</span>
                <span className="muted mt-0.5 block truncate">
                  {app.notes
                    ? `Personal instructions agents read before using ${title}`
                    : `No notes yet — tell agents how you prefer to use ${title}`}
                </span>
              </span>
              <Badge tone={app.notes ? "success" : "default"}>{app.notes ? "Configured" : "Empty"}</Badge>
              <ChevronRight className="size-4 shrink-0 text-default-400 group-hover:text-foreground" />
            </button>
          ))}
        </div>
      ) : (
        <div className="space-y-8">
          {filtered.apps.map(({ app, title, includeNotes, skills, offered, missing }) => (
            <section key={app.app}>
              <div className="mb-2 flex items-center gap-2.5">
                <AppIcon name={app.app} small />
                <h2 className="truncate text-[15px] font-medium">{title}</h2>
                <span className="text-xs text-default-400">
                  {plural(skills.length + offered.length + (includeNotes ? 1 : 0) + missing.length, "item")}
                </span>
                <div className="ml-auto flex items-center gap-1">
                  <Button
                    variant="light"
                    size="sm"
                    className="text-default-500"
                    onClick={() => onNewSkill(app.app)}
                  >
                    <Plus className="size-3.5" />
                    <span className="max-sm:hidden">New skill</span>
                  </Button>
                  <Button
                    variant="light"
                    size="icon"
                    title={`Open ${title}`}
                    aria-label={`Open ${title}`}
                    onClick={() => go(`apps/${app.app}`)}
                  >
                    <ArrowUpRight className="size-4" />
                  </Button>
                </div>
              </div>
              <div className="divide-y divide-divider border-t border-divider">
                {includeNotes && (
                  <SkillRow
                    icon={<FileText className="size-4" />}
                    title="Usage notes"
                    about={
                      app.notes
                        ? `Personal instructions agents read before using ${title}`
                        : `Add preferences or rules for how agents should use ${title}`
                    }
                    badge={!app.notes ? <Badge>Empty</Badge> : undefined}
                    onClick={() => go(`skills/${app.app}`)}
                  />
                )}
                {skills.map((s) => (
                  <SkillRow
                    key={s.name}
                    icon={<BookOpen className="size-4" />}
                    title={s.name.split("/").pop()!}
                    about={s.about || "Markdown playbook read by agents on demand"}
                    onClick={() => go(`skills/${s.name}`)}
                  />
                ))}
                {offered.map((s) => (
                  <SkillRow
                    key={s.name}
                    icon={<BookOpen className="size-4" />}
                    title={s.name.split("/").pop()!}
                    about={s.about || `Provided directly by ${title}`}
                    badge={<Badge>Built-in</Badge>}
                    onClick={() => go(`skills/${s.name}`)}
                  />
                ))}
                {missing.map((m) => (
                  <div key={m} className="flex items-center gap-3 py-3.5">
                    <span className="grid size-8 shrink-0 place-items-center rounded-lg border border-dashed border-default-300 text-default-400">
                      <Download className="size-4" />
                    </span>
                    <div className="min-w-0 flex-1">
                      <div className="flex items-center gap-2">
                        <span className="truncate text-[14px] font-medium">{m.split("/").pop()}</span>
                        <Badge>Maker skill</Badge>
                      </div>
                      <p className="muted truncate">Available to install from {title}’s maker</p>
                    </div>
                    <Button variant="bordered" size="sm" onClick={() => run(["skills", "add", m])}>
                      <Download className="size-3.5" />
                      Install
                    </Button>
                  </div>
                ))}
              </div>
            </section>
          ))}

          {filtered.general.length > 0 && (
            <section>
              <div className="mb-2 flex items-center gap-2.5">
                <span
                  aria-hidden
                  className="flex size-7 shrink-0 items-center justify-center rounded-lg bg-default-50 text-default-500 ring-1 ring-inset ring-divider dark:bg-content1"
                >
                  <Layers className="size-3.5" />
                </span>
                <h2 className="truncate text-[15px] font-medium">General</h2>
                <span className="text-xs text-default-400">{plural(filtered.general.length, "skill")}</span>
                <div className="ml-auto flex items-center gap-1">
                  <Button variant="light" size="sm" className="text-default-500" onClick={() => onNewSkill("")}>
                    <Plus className="size-3.5" />
                    <span className="max-sm:hidden">New skill</span>
                  </Button>
                </div>
              </div>
              <div className="divide-y divide-divider border-t border-divider">
                {filtered.general.map((s) => (
                  <SkillRow
                    key={s.name}
                    icon={<BookOpen className="size-4" />}
                    title={s.name}
                    about={s.about || "General playbook available across any app"}
                    onClick={() => go(`skills/${s.name}`)}
                  />
                ))}
              </div>
            </section>
          )}
        </div>
      )}
    </div>
  );
}

function SkillRow({
  icon,
  title,
  about,
  badge,
  onClick,
}: {
  icon: React.ReactNode;
  title: string;
  about: string;
  badge?: React.ReactNode;
  onClick: () => void;
}) {
  return (
    <button
      onClick={onClick}
      className="group flex w-full items-center gap-3 py-3.5 text-left transition-colors hover:bg-default-100/50"
    >
      <span className="grid size-8 shrink-0 place-items-center rounded-lg bg-default-100 text-default-500">
        {icon}
      </span>
      <span className="min-w-0 flex-1">
        <span className="flex items-center gap-2">
          <span className="truncate text-[14px] font-medium">{title}</span>
          {badge}
        </span>
        <span className="muted mt-0.5 block truncate">{about}</span>
      </span>
      <ChevronRight className="size-4 shrink-0 text-default-400 group-hover:text-foreground" />
    </button>
  );
}

function SkillDetail({
  name,
  data,
  onNewSkill,
}: {
  name: string;
  data?: SkillsData;
  onNewSkill: (scope?: string) => void;
}) {
  const menuTrigger = useRef<HTMLButtonElement>(null);
  const [confirmDelete, setConfirmDelete] = useState(false);

  if (!data) return <Skeleton rows={5} />;
  const pick = findSkill(data, name);

  if (!pick) {
    return (
      <div className="space-y-6">
        <nav aria-label="Breadcrumb" className="line text-default-500 md:absolute md:top-6 md:left-8">
          <button className="hover:text-foreground" onClick={() => go("skills")}>Skills</button>
          <ChevronRight className="size-4 shrink-0" />
          <span className="truncate text-foreground">{name}</span>
        </nav>
        <Empty>
          <p>Skill “{name}” was not found.</p>
          <div className="mt-4">
            <Button variant="bordered" onClick={() => go("skills")}>Back to skills</Button>
          </div>
        </Empty>
      </div>
    );
  }

  // Sibling items in the same app (or general skills) for 1-click switching without a second sidebar.
  const siblings: [string, string][] = pick.appId
    ? (() => {
        const app = data.apps.find((a) => a.app === pick.appId);
        if (!app) return [];
        return [
          [app.app, "Usage notes"],
          ...app.skills.map((s): [string, string] => [s.name, s.name.split("/").pop()!]),
          ...app.offered.map((o): [string, string] => [o.name, `${o.name.split("/").pop()!} (built-in)`]),
        ];
      })()
    : data.general.map((g): [string, string] => [g.name, g.name]);

  const title = pick.kind === "notes" ? `${pick.appTitle} notes` : pick.shortName;
  const subtitle =
    pick.kind === "notes"
      ? `Instructions agents read before using ${pick.appTitle}`
      : pick.about || (pick.appTitle ? `Playbook for ${pick.appTitle}` : "General playbook for agents");

  return (
    <div className="space-y-6">
      <nav aria-label="Breadcrumb" className="line flex-wrap text-default-500 md:absolute md:top-6 md:left-8">
        <button className="hover:text-foreground" onClick={() => go("skills")}>Skills</button>
        <ChevronRight className="size-4 shrink-0" />
        {pick.appId && (
          <>
            <button className="hover:text-foreground" onClick={() => go(`apps/${pick.appId}`)}>
              {pick.appTitle}
            </button>
            <ChevronRight className="size-4 shrink-0" />
          </>
        )}
        <span className="truncate text-foreground">{pick.shortName}</span>
      </nav>

      <div className="line flex-wrap max-sm:gap-y-3">
        {pick.appId ? (
          <AppIcon name={pick.appId} />
        ) : (
          <span
            aria-hidden
            className="flex size-10 shrink-0 items-center justify-center rounded-[10px] bg-default-50 text-default-500 ring-1 ring-inset ring-divider dark:bg-content1"
          >
            <BookOpen className="size-5" />
          </span>
        )}
        <div className="min-w-44 flex-1">
          <div className="flex items-center gap-2">
            <h1 className="truncate text-xl font-medium tracking-tight">{title}</h1>
            {pick.kind === "offered" && <Badge>Built-in</Badge>}
          </div>
          <p className="muted truncate" title={subtitle}>{subtitle}</p>
        </div>

        <div className="line ml-auto">
          {siblings.length > 1 && (
            <Select
              label={pick.appTitle ? `Switch ${pick.appTitle} skill` : "Switch skill"}
              value={pick.name}
              options={siblings}
              onChange={(next) => go(`skills/${next}`, true)}
              className="max-w-48"
            />
          )}
          <Menu.Root>
            <Menu.Trigger asChild>
              <Button
                ref={menuTrigger}
                variant="light"
                size="icon"
                aria-label="Skill actions"
                className="data-[state=open]:bg-default-200"
              >
                <Ellipsis />
              </Button>
            </Menu.Trigger>
            <Menu.Portal>
              <Menu.Content align="end" sideOffset={5} collisionPadding={10} className="popup min-w-48">
                {pick.appId && (
                  <Menu.Item className="menu-item" onSelect={() => go(`apps/${pick.appId}`)}>
                    <ArrowUpRight className="size-4" />
                    Open {pick.appTitle}
                  </Menu.Item>
                )}
                <Menu.Item className="menu-item" onSelect={() => onNewSkill(pick.appId ?? "")}>
                  <Plus className="size-4" />
                  New skill
                </Menu.Item>
                {pick.kind === "skill" && (
                  <>
                    <Menu.Separator className="my-1 border-t border-divider" />
                    <Menu.Item
                      className="menu-item text-danger-ink data-highlighted:bg-danger/10"
                      onSelect={() => setConfirmDelete(true)}
                    >
                      <Trash2 className="size-4" />
                      Delete skill
                    </Menu.Item>
                  </>
                )}
              </Menu.Content>
            </Menu.Portal>
          </Menu.Root>
        </div>
      </div>

      <ConfirmDialog
        open={confirmDelete}
        returnFocus={menuTrigger.current}
        onClose={() => setConfirmDelete(false)}
        title="Delete skill?"
        action="Delete skill"
        onConfirm={async () => {
          await del(`/skill?name=${encodeURIComponent(pick.name)}`);
          await refreshAll();
          go("skills", true);
        }}
      >
        This permanently removes <span className="font-mono text-foreground">{pick.name}</span> from your skill library.
      </ConfirmDialog>

      {pick.kind === "offered" ? (
        <Card className="space-y-3 p-6">
          <div className="flex items-center gap-2 font-mono text-[12.5px] text-default-500">
            <span>{pick.name}</span>
            <Badge>Read-only</Badge>
          </div>
          {pick.about && <p className="text-[14px] leading-relaxed">{pick.about}</p>}
          <p className="muted">
            This skill is provided directly by {pick.appTitle ?? "the app"} itself, so agents can use it automatically
            and there is nothing to edit or download locally.
          </p>
        </Card>
      ) : (
        <Editor key={pick.name} pick={pick} />
      )}
    </div>
  );
}

function Editor({ pick }: { pick: Pick }) {
  const path = `/skill?name=${encodeURIComponent(pick.name)}`;
  const { data } = useApi<{ text: string }>(path);
  const [text, setText] = useState<string | null>(data?.text ?? null);
  const [status, setStatus] = useState("");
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
      api<SkillsData>("/skills")
        .then((fresh) => setCached("/skills", fresh))
        .catch(() => {});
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

  const hint =
    pick.kind === "notes"
      ? `How do you like ${pick.appTitle} used? Write it in plain words. Agents read this before they use ${pick.appTitle}.`
      : "";

  const isError = Boolean(status) && status !== "saving" && status !== "saved";

  return (
    <Card className="flex h-[64dvh] min-h-80 flex-col sm:h-[max(420px,calc(100dvh-250px))]">
      <div className="flex h-10 shrink-0 items-center gap-3 border-b border-divider px-4 font-mono text-[12px]">
        <span className="min-w-0 truncate text-default-500">
          <span className="hidden sm:inline">~/.gw/skills/</span>
          <span className="text-foreground">{pick.kind === "notes" ? `${pick.name}.md` : pick.name}</span>
        </span>
        <span
          role="status"
          className={cn(
            "ml-auto flex shrink-0 items-center gap-1.5 font-sans text-[12px] text-default-400",
            isError && "text-danger-ink",
          )}
        >
          {status === "saving" && "Saving…"}
          {status === "saved" && (
            <>
              <Check className="size-3.5 text-success-ink" />
              Saved
            </>
          )}
          {isError && status}
        </span>
      </div>
      {text === null ? (
        <div className="flex-1" />
      ) : (
        <Code value={text} language="markdown" onChange={change} onBlur={flush} onSave={flush} placeholder={hint} />
      )}
      <div className="flex min-h-8 shrink-0 flex-wrap items-center gap-x-4 gap-y-1 border-t border-divider px-4 font-mono text-[10.5px] text-default-400">
        <span>
          <kbd>⌘S</kbd> save now
        </span>
        <span>auto-saves as you type</span>
        <span className="ml-auto hidden sm:inline">
          {pick.kind === "notes"
            ? `read automatically before using ${pick.appTitle}`
            : "description in frontmatter tells agents when to load this"}
        </span>
      </div>
    </Card>
  );
}

function NewSkillDialog({
  open,
  initialScope,
  apps,
  onClose,
}: {
  open: boolean;
  initialScope: string;
  apps: SkillApp[];
  onClose: () => void;
}) {
  const [scope, setScope] = useState(initialScope);
  const [rawName, setRawName] = useState("");
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState("");

  useEffect(() => {
    if (open) {
      setScope(initialScope);
      setRawName("");
      setError("");
      setSaving(false);
    }
  }, [open, initialScope]);

  const cleaned = normalizeSkillId(rawName);
  const fullName = !cleaned ? "" : scope && !cleaned.includes("/") ? `${scope}/${cleaned}` : cleaned;
  const shortName = fullName.split("/").pop() ?? "";
  const previewPath = !fullName
    ? scope
      ? `~/.gw/skills/${scope}/my-skill/SKILL.md`
      : "~/.gw/skills/my-skill.md"
    : fullName.includes("/")
      ? `~/.gw/skills/${fullName}/SKILL.md`
      : `~/.gw/skills/${fullName}.md`;

  const submit = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!fullName || saving) return;
    setSaving(true);
    setError("");
    try {
      await put("/skill", { name: fullName, text: NEW_SKILL(shortName || fullName) });
      await refreshAll();
      onClose();
      go(`skills/${fullName}`);
    } catch (err) {
      setError((err as Error).message);
      setSaving(false);
    }
  };

  const scopeOptions: [string, string][] = [
    ["", "General (any app)"],
    ...apps.map((a): [string, string] => [a.app, a.title ?? a.app]),
  ];

  return (
    <Dialog open={open} onClose={onClose} title="New skill">
      <form className="space-y-4 p-6" onSubmit={submit}>
        <div>
          <h2 className="pr-9">New skill</h2>
          <p className="muted mt-1">Create a markdown playbook agents can load when needed.</p>
        </div>
        {apps.length > 0 && (
          <label className="block text-sm">
            App
            <Select
              label="App"
              value={scope}
              options={scopeOptions}
              onChange={(v) => {
                setScope(v);
                setError("");
              }}
              className="mt-1.5 w-full"
            />
          </label>
        )}
        <label className="block text-sm">
          Skill name
          <Input
            data-initial-focus
            required
            value={rawName}
            placeholder="meeting-prep"
            onChange={(e) => {
              setRawName(e.target.value);
              setError("");
            }}
          />
        </label>
        <p className="truncate font-mono text-[11.5px] text-default-400" title={previewPath}>
          {previewPath}
        </p>
        {error && (
          <p role="alert" className="text-sm text-danger-ink">
            {error}
          </p>
        )}
        <div className="flex justify-end gap-2 pt-1">
          <Button type="button" variant="bordered" size="md" onClick={onClose}>
            Cancel
          </Button>
          <Button type="submit" variant="solid" size="md" disabled={!fullName || saving}>
            {saving ? "Creating…" : "Create skill"}
          </Button>
        </div>
      </form>
    </Dialog>
  );
}
