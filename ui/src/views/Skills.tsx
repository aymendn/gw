import { useEffect, useMemo, useRef, useState } from "react";
import { ArrowUpRight, BookOpen, ChevronRight, Download, FileText, Layers, Plus } from "lucide-react";
import { plural, put, refreshAll, useApi, type SkillApp, type Skills as SkillsData } from "@/api";
import { useRun } from "@/run";
import { go, pinHeading, scrollMainTop } from "@/router";
import { cn } from "@/lib/utils";
import AppIcon from "@/components/AppIcon";
import { SplitWorkspace } from "@/components/SplitWorkspace";
import { SkillEditorPanel } from "@/components/SkillEditorPanel";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Dialog } from "@/components/ui/dialog";
import { Input, SearchInput } from "@/components/ui/input";
import { Segmented } from "@/components/ui/segmented";
import { Empty, Skeleton } from "@/components/ui/section";
import { Select } from "@/components/ui/select";

type ViewTab = "all" | "skills" | "notes" | "available";

const NEW_SKILL = (title: string) =>
  `---\ndescription: What it's for. Agents see only this line until they need it.\n---\n\n# ${title}\n\n`;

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

  return (
    <>
      <SplitWorkspace
        open={Boolean(name)}
        detailKey={name}
        detailLabel="Skill editor"
        onClose={() => go("skills")}
        detail={
          name ? (
            <SkillEditorPanel name={name} data={data} onClose={() => go("skills")} onNewSkill={openCreate} />
          ) : null
        }
        master={(compact) => (
          <SkillsDirectory data={data} activeName={name} compact={compact} onNewSkill={openCreate} />
        )}
      />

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
  activeName,
  compact,
  onNewSkill,
}: {
  data?: SkillsData;
  activeName: string | null;
  compact: boolean;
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

  const tabOptions = [
    { value: "all" as const, label: "All", count: counts?.all },
    { value: "skills" as const, label: "Skills", count: counts?.skills },
    { value: "notes" as const, label: compact ? "Notes" : "App notes", shortLabel: "Notes", count: counts?.notes },
    ...(counts?.missing
      ? [{ value: "available" as const, label: "Available", count: counts.missing }]
      : []),
  ];

  const hasFilters = Boolean(query.trim()) || effectiveAppFilter !== "all";
  const emptyResults = filtered && filtered.apps.length === 0 && filtered.general.length === 0;

  return (
    <div className={cn(compact ? "space-y-4" : "space-y-6")}>
      <div ref={heading} className="flex flex-wrap items-start justify-between gap-3">
        <div className="min-w-0">
          <h1 className={cn("font-semibold tracking-tight", compact ? "text-[19px]" : "text-[22px]")}>Skills</h1>
          {!compact && (
            <p className="mt-1 text-[13.5px] text-default-500">
              Instructions and playbooks agents read before using your apps
            </p>
          )}
        </div>
        <div className="line shrink-0">
          {activeTab === "available" && allMissing.length > 1 && (
            <Button
              variant="bordered"
              size="sm"
              onClick={async () => {
                for (const m of allMissing) if (!(await run(["skills", "add", m])).ok) break;
              }}
            >
              <Download className="size-3.5" />
              <span>Install all</span>
            </Button>
          )}
          <Button
            variant="solid"
            size="sm"
            onClick={() =>
              onNewSkill(effectiveAppFilter !== "all" && effectiveAppFilter !== "general" ? effectiveAppFilter : "")
            }
          >
            <Plus className="size-3.5" />
            <span>{compact ? "New" : "New skill"}</span>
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
          id="skills-view"
          aria-label="Skills views"
          size={compact ? "sm" : "default"}
          value={activeTab}
          onChange={(id) => {
            scrollMainTop();
            setTab(id);
            setAppFilter("all");
          }}
          options={tabOptions}
        />
        <SearchInput
          value={query}
          onChange={(val) => {
            setQuery(val);
            pinHeading(heading.current);
          }}
          placeholder="Search skills"
          ariaLabel="Search skills"
          className={cn(compact ? "w-full" : "sm:max-w-60")}
        />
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
                <Plus className="size-4" /> Add app
              </Button>
            ) : (
              <Button variant="solid" onClick={() => onNewSkill()}>
                <Plus className="size-4" /> Create your first skill
              </Button>
            )}
          </div>
        </Empty>
      ) : activeTab === "notes" ? (
        <div className="space-y-1">
          {filtered.apps.map(({ app, title }) => {
            const selected = activeName === app.app;
            return (
              <button
                key={app.app}
                aria-current={selected ? "true" : undefined}
                onClick={() => go(`skills/${app.app}`)}
                className={cn(
                  "group flex w-full items-center gap-3 rounded-2xl px-3.5 py-3 text-left transition-all duration-150",
                  selected
                    ? "bg-default-100 shadow-raised dark:bg-default-200/75"
                    : "hover:bg-default-100/65 dark:hover:bg-default-100/70",
                )}
              >
                <AppIcon name={app.app} small={compact} />
                <span className="min-w-0 flex-1">
                  <span className="block truncate text-[14px] font-medium">{title}</span>
                  <span className="muted mt-0.5 block truncate text-[12.5px]">
                    {app.notes
                      ? `Instructions read before using ${title}`
                      : `No notes yet — tell agents how you use ${title}`}
                  </span>
                </span>
                <Badge tone={app.notes ? "success" : "default"}>{app.notes ? "Configured" : "Empty"}</Badge>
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
          })}
        </div>
      ) : (
        <div className={cn(compact ? "space-y-5" : "space-y-7")}>
          {filtered.apps.map(({ app, title, includeNotes, skills, offered, missing }) => (
            <section key={app.app}>
              <div className="mb-2 flex items-center gap-2 px-1">
                <AppIcon name={app.app} small />
                <h2 className="truncate text-[14.5px] font-semibold">{title}</h2>
                <span className="text-xs text-default-400 tabular-nums">
                  {plural(skills.length + offered.length + (includeNotes ? 1 : 0) + missing.length, "item")}
                </span>
                <div className="ml-auto flex items-center gap-0.5">
                  <Button
                    variant="light"
                    size="sm"
                    className="h-7 px-2 text-xs text-default-500"
                    onClick={() => onNewSkill(app.app)}
                  >
                    <Plus className="size-3.5" />
                    {!compact && <span className="max-sm:hidden">New skill</span>}
                  </Button>
                  {!compact && (
                    <Button
                      variant="light"
                      size="icon-sm"
                      title={`Open ${title} in Apps`}
                      aria-label={`Open ${title} in Apps`}
                      onClick={() => go(`apps/${app.app}`)}
                    >
                      <ArrowUpRight className="size-3.5" />
                    </Button>
                  )}
                </div>
              </div>
              <div className="space-y-1">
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
                    selected={activeName === app.app}
                    compact={compact}
                    onClick={() => go(`skills/${app.app}`)}
                  />
                )}
                {skills.map((s) => (
                  <SkillRow
                    key={s.name}
                    icon={<BookOpen className="size-4" />}
                    title={s.name.split("/").pop()!}
                    about={s.about || "Markdown playbook read by agents on demand"}
                    selected={activeName === s.name}
                    compact={compact}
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
                    selected={activeName === s.name}
                    compact={compact}
                    onClick={() => go(`skills/${s.name}`)}
                  />
                ))}
                {missing.map((m) => (
                  <div
                    key={m}
                    className="flex items-center gap-3 rounded-2xl border border-dashed border-divider px-3.5 py-3"
                  >
                    <span className="grid size-8 shrink-0 place-items-center rounded-xl bg-default-100 text-default-400">
                      <Download className="size-4" />
                    </span>
                    <div className="min-w-0 flex-1">
                      <div className="flex items-center gap-2">
                        <span className="truncate text-[13.5px] font-medium">{m.split("/").pop()}</span>
                        <Badge>Maker skill</Badge>
                      </div>
                      <p className="muted truncate text-[12.5px]">Available from {title}’s maker</p>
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
              <div className="mb-2 flex items-center gap-2 px-1">
                <span
                  aria-hidden
                  className="flex size-7 shrink-0 items-center justify-center rounded-lg bg-content1 text-default-500 shadow-raised dark:bg-default-100"
                >
                  <Layers className="size-3.5" />
                </span>
                <h2 className="truncate text-[14.5px] font-semibold">General</h2>
                <span className="text-xs text-default-400 tabular-nums">
                  {plural(filtered.general.length, "skill")}
                </span>
                <div className="ml-auto flex items-center gap-1">
                  <Button
                    variant="light"
                    size="sm"
                    className="h-7 px-2 text-xs text-default-500"
                    onClick={() => onNewSkill("")}
                  >
                    <Plus className="size-3.5" />
                    {!compact && <span className="max-sm:hidden">New skill</span>}
                  </Button>
                </div>
              </div>
              <div className="space-y-1">
                {filtered.general.map((s) => (
                  <SkillRow
                    key={s.name}
                    icon={<BookOpen className="size-4" />}
                    title={s.name}
                    about={s.about || "General playbook available across any app"}
                    selected={activeName === s.name}
                    compact={compact}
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
  selected,
  compact,
  onClick,
}: {
  icon: React.ReactNode;
  title: string;
  about: string;
  badge?: React.ReactNode;
  selected: boolean;
  compact: boolean;
  onClick: () => void;
}) {
  return (
    <button
      aria-current={selected ? "true" : undefined}
      onClick={onClick}
      className={cn(
        "group flex w-full items-center gap-3 rounded-2xl px-3.5 py-2.5 text-left transition-all duration-150",
        selected
          ? "bg-default-100 shadow-raised dark:bg-default-200/75"
          : "hover:bg-default-100/65 dark:hover:bg-default-100/70",
      )}
    >
      <span
        className={cn(
          "grid size-8 shrink-0 place-items-center rounded-xl transition-colors",
          selected
            ? "bg-content1 text-foreground shadow-card dark:bg-default-100"
            : "bg-default-100 text-default-500 group-hover:bg-content1 group-hover:text-foreground",
        )}
      >
        {icon}
      </span>
      <span className="min-w-0 flex-1">
        <span className="flex items-center gap-2">
          <span className="truncate text-[13.5px] font-medium">{title}</span>
          {badge}
        </span>
        <span className={cn("muted mt-0.5 block truncate", compact ? "text-[12px]" : "text-[12.5px]")}>{about}</span>
      </span>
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
          <label className="block text-[13px] font-medium">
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
        <label className="block text-[13px] font-medium">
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
