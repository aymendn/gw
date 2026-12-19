import { DropdownMenu as Menu } from "radix-ui";
import { useEffect, useRef, useState } from "react";
import {
  ArrowLeft,
  BookOpen,
  Check,
  ChevronRight,
  Download,
  Ellipsis,
  FileText,
  Plus,
  RotateCw,
  Save,
  Square,
  Trash2,
  Wrench,
  X,
} from "lucide-react";
import {
  fixOf,
  patch,
  refreshAll,
  useApi,
  type AppDetail,
  type AppRow,
  type Rule,
  type Skills,
  type State,
  type Tool,
} from "@/api";
import { useRun } from "@/run";
import { go } from "@/router";
import { cn } from "@/lib/utils";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { ConfirmDialog, Dialog } from "@/components/ui/dialog";
import { Input, SearchInput } from "@/components/ui/input";
import { Segmented } from "@/components/ui/segmented";
import { Select } from "@/components/ui/select";
import { Switch } from "@/components/ui/switch";
import { Empty, Skeleton } from "@/components/ui/section";
import AppIcon from "@/components/AppIcon";
import { SkillEditorPanel } from "@/components/SkillEditorPanel";
import AddDialog from "./AddDialog";
import { Reconnect, Status } from "./Shared";
import Playground from "./Playground";
import Policy from "./Policy";
import { CallRow } from "./Activity";

const RULES = { free: "runs freely", asks: "asks you", blocked: "hidden from agents" } as const;
const RULE_SHORT = { free: "runs", asks: "asks", blocked: "off" } as const;
const MODE = { deny: "read-only", dialog: "ask me", off: "auto-accept" } as const;
const RULE_ON = {
  free: "bg-success/16 text-success-ink",
  asks: "bg-warning/18 text-warning-ink",
  blocked: "bg-danger/15 text-danger-ink",
} as const;

type PanelTab = "overview" | "tools" | "skills" | "policy";

export default function AppDialog({
  id,
  state,
  onClose,
}: {
  id: string;
  state?: State;
  onClose: () => void;
}) {
  const [tab, setTab] = useState<PanelTab>("overview");
  const [editingSkill, setEditingSkill] = useState<string | null>(null);
  const menuTrigger = useRef<HTMLButtonElement>(null);
  const bodyRef = useRef<HTMLDivElement>(null);
  const [remove, setRemove] = useState(false);
  const [adding, setAdding] = useState(false);
  const run = useRun();

  const app = state?.apps.find((a) => a.id === id);
  const { data: detail, reload, error } = useApi<AppDetail>("/app?name=" + encodeURIComponent(id));
  const { data: skills } = useApi<Skills>("/skills");

  // Reset inline skill view when switching to a different app.
  useEffect(() => {
    setEditingSkill(null);
  }, [id]);

  if (!state) {
    return (
      <div className="flex h-full flex-col">
        <div className="flex items-center justify-between border-b border-divider px-5 py-3.5">
          <span className="font-medium text-default-400">Loading app…</span>
          <Button variant="light" size="icon" onClick={onClose} aria-label="Close">
            <X className="size-4" />
          </Button>
        </div>
        <div className="p-6">
          <Skeleton rows={4} />
        </div>
      </div>
    );
  }

  if (!app) {
    return (
      <div className="flex h-full flex-col">
        <div className="flex items-center justify-between border-b border-divider px-5 py-3.5">
          <Button variant="light" size="sm" onClick={onClose} className="-ml-2">
            <ArrowLeft className="size-3.5" />
            Apps
          </Button>
          <Button variant="light" size="icon" onClick={onClose} aria-label="Close">
            <X className="size-4" />
          </Button>
        </div>
        <div className="p-6">
          <Empty>
            <p>Account “{id}” is unavailable.</p>
            <div className="mt-4">
              <Button variant="bordered" onClick={onClose}>
                Back to Apps
              </Button>
            </div>
          </Empty>
        </div>
      </div>
    );
  }

  const appTitle = app.title || app.app;

  // Inline markdown skill editor right inside the App side panel — with clear Back & Close!
  if (editingSkill) {
    return (
      <SkillEditorPanel
        name={editingSkill}
        data={skills}
        onBack={() => setEditingSkill(null)}
        backLabel={`Back to ${appTitle}`}
        onClose={onClose}
        showOpenInSkills
      />
    );
  }

  const siblings = state.apps.filter((a) => a.app === app.app);
  const own = skills?.apps.find((a) => a.app === id) ?? skills?.apps.find((a) => a.app === app.app);
  const fix = fixOf(app.problem);

  const switchTab = (next: PanelTab) => {
    setTab(next);
    bodyRef.current?.scrollTo({ top: 0 });
  };

  return (
    <div className="flex h-full min-h-0 flex-col">
      {/* Sticky top panel header */}
      <header className="shrink-0 space-y-3.5 border-b border-divider px-5 pt-3.5 pb-3.5 sm:px-6">
        {/* Action bar: Back (mobile) / Context label + actions + Close */}
        <div className="flex items-center justify-between gap-2">
          <div className="flex min-w-0 items-center gap-2">
            <Button variant="light" size="sm" onClick={onClose} className="-ml-2 px-2.5 lg:hidden">
              <ArrowLeft className="size-3.5" />
              <span>Apps</span>
            </Button>
            {siblings.length > 1 ? (
              <div className="flex min-w-0 items-center gap-2">
                <span className="hidden text-xs text-default-400 sm:inline">Account</span>
                <Select
                  label="Switch account"
                  value={id}
                  onChange={(value) => go("apps/" + value, true)}
                  options={siblings.map((s) => [s.id, s.identity || s.alias || s.id])}
                  className="h-8 max-w-52 rounded-full text-xs"
                />
              </div>
            ) : (
              <span className="hidden text-xs text-default-400 lg:inline">
                {app.identity || app.alias || app.app}
              </span>
            )}
          </div>

          <div className="flex items-center gap-1.5">
            {(app.problem || app.auth_warning) && <Reconnect app={app} />}
            <Menu.Root>
              <Menu.Trigger asChild>
                <Button
                  ref={menuTrigger}
                  variant="light"
                  size="icon"
                  aria-label="Account actions"
                  className="data-[state=open]:bg-default-100"
                >
                  <Ellipsis className="size-4" />
                </Button>
              </Menu.Trigger>
              <Menu.Portal>
                <Menu.Content align="end" sideOffset={6} collisionPadding={12} className="popup min-w-48">
                  <Menu.Label className="max-w-60 truncate px-3 py-1.5 text-xs text-default-400">
                    {app.identity || app.alias || id}
                  </Menu.Label>
                  <Menu.Item className="menu-item" onSelect={() => setAdding(true)}>
                    <Plus className="size-4 text-default-400" />
                    Add account
                  </Menu.Item>
                  <Menu.Item className="menu-item" onSelect={() => run(["index", id])}>
                    <RotateCw className="size-4 text-default-400" />
                    Refresh tools
                  </Menu.Item>
                  {app.running && (
                    <Menu.Item className="menu-item" onSelect={() => run(["stop", id])}>
                      <Square className="size-4 text-default-400" />
                      Stop server
                    </Menu.Item>
                  )}
                  <Menu.Separator className="my-1 border-t border-divider" />
                  <Menu.Item
                    className="menu-item text-danger-ink data-highlighted:bg-danger/10"
                    onSelect={() => setRemove(true)}
                  >
                    <Trash2 className="size-4" />
                    Remove account
                  </Menu.Item>
                </Menu.Content>
              </Menu.Portal>
            </Menu.Root>
            <Button
              variant="bordered"
              size="icon"
              onClick={onClose}
              aria-label="Close panel"
              title="Close (Esc)"
              className="text-default-500 hover:text-foreground"
            >
              <X className="size-4" />
            </Button>
          </div>
        </div>

        {/* App identity */}
        <div className="flex items-center gap-3.5">
          <AppIcon size="lg" name={app.app} url={app.icon_url} />
          <div className="min-w-0 flex-1">
            <div className="flex flex-wrap items-center gap-2">
              <h2 className="truncate text-[18px] font-semibold tracking-tight">{appTitle}</h2>
              {app.community && <Badge tone="warning">Community</Badge>}
              <Status rows={[app]} />
            </div>
            <p className="muted mt-0.5 truncate">{app.about || app.app}</p>
          </div>
        </div>

        {/* Sliding tab control */}
        <Segmented
          id={`app-tabs-${id}`}
          aria-label="App sections"
          value={tab}
          onChange={switchTab}
          options={[
            { value: "overview", label: "Overview" },
            { value: "tools", label: "Tools & Playground", shortLabel: "Tools", count: detail?.tools.length },
            {
              value: "skills",
              label: "Skills & Notes",
              shortLabel: "Skills",
              count: own ? own.skills.length + own.offered.length + 1 : undefined,
            },
            { value: "policy", label: "Auth & Policy", shortLabel: "Policy" },
          ]}
        />
      </header>

      {/* Scrollable panel body */}
      <div ref={bodyRef} className="min-h-0 flex-1 overflow-y-auto overscroll-contain px-5 py-5 sm:px-6">
        <div key={`${id}-${tab}`} className="space-y-6 animate-fade">
          {(app.problem || app.auth_warning) && (
            <div className="notice">
              <span className="min-w-0 flex-1 break-words">{app.problem || app.auth_warning}</span>
              {fix && (
                <Button variant="solid" size="sm" onClick={() => run(fix)}>
                  <Wrench className="size-3.5" />
                  Fix
                </Button>
              )}
            </div>
          )}

          {error && (
            <p role="alert" className="notice">
              {error.message}
            </p>
          )}

          {tab === "overview" && (
            <>
              <Section title="Connected accounts" count={siblings.length}>
                <div className="overflow-hidden rounded-2xl border border-divider bg-content1 divide-y divide-divider">
                  {siblings.map((s, i) => {
                    const selected = s.id === id;
                    return (
                      <button
                        key={s.id}
                        aria-pressed={selected}
                        onClick={() => go("apps/" + s.id, true)}
                        className={cn(
                          "flex min-h-15 w-full items-center gap-3 px-4 py-3 text-left transition-colors",
                          selected ? "bg-default-100/75 dark:bg-default-200/45" : "hover:bg-default-100/50",
                        )}
                      >
                        <span
                          className={cn(
                            "grid size-9 shrink-0 place-items-center rounded-full text-sm font-semibold uppercase text-white",
                            i % 2 ? "bg-indigo-600" : "bg-blue-600",
                          )}
                        >
                          {(s.identity || s.alias || s.id)[0]}
                        </span>
                        <span className="min-w-0 flex-1">
                          <span className="block truncate text-[13.5px] font-medium">
                            {s.identity || s.alias || s.id}
                          </span>
                          <span className="block truncate text-[12px] text-default-500">
                            {s.identity ? s.alias || s.id : s.app}
                            {s.default && " · Default"}
                            {!s.enabled && " · Disabled"}
                          </span>
                        </span>
                        {selected ? (
                          <Badge tone="primary">
                            <Check className="size-3" />
                            Active
                          </Badge>
                        ) : (
                          <ChevronRight className="size-4 text-default-400" />
                        )}
                      </button>
                    );
                  })}
                  <button
                    className="flex min-h-13 w-full items-center gap-3 px-4 py-2.5 text-[13px] font-medium text-default-500 transition-colors hover:bg-default-100/60 hover:text-foreground"
                    onClick={() => setAdding(true)}
                  >
                    <span className="grid size-8 place-items-center rounded-full bg-default-100 text-foreground">
                      <Plus className="size-4" />
                    </span>
                    Connect another account
                  </button>
                </div>
              </Section>

              <Section title="About">
                <dl className="overflow-hidden rounded-2xl border border-divider bg-content1 divide-y divide-divider">
                  {Object.entries({
                    Category: app.category,
                    Authentication: app.auth_kind === "oauth" ? "OAuth" : app.auth_kind,
                    Tools: app.tools ?? "Not indexed",
                    Skills: app.skills,
                  }).map(([label, value]) => (
                    <div
                      key={label}
                      className="grid grid-cols-[minmax(120px,30%)_minmax(0,1fr)] items-center gap-3 break-words px-4 py-3 text-[13.5px]"
                    >
                      <dt className="text-default-500">{label}</dt>
                      <dd className="font-medium">{value || (value === 0 ? 0 : "—")}</dd>
                    </div>
                  ))}
                </dl>
              </Section>

              <details className="overflow-hidden rounded-2xl border border-divider bg-content1 px-4 py-3.5">
                <summary className="cursor-pointer text-[14px] font-medium">Edit app details</summary>
                <div className="mt-4 border-t border-divider pt-4">
                  <AppMetadata app={app} />
                </div>
              </details>

              <details className="overflow-hidden rounded-2xl border border-divider bg-content1 px-4 py-3.5">
                <summary className="cursor-pointer text-[14px] font-medium">
                  Account settings · {app.alias || id}
                </summary>
                <div className="mt-4 border-t border-divider pt-4">
                  <Edit app={app} siblings={siblings} />
                </div>
              </details>

              {detail && detail.calls.length > 0 && (
                <Section title="Recent calls" count={detail.calls.length}>
                  <div className="overflow-hidden rounded-2xl border border-divider bg-content1 px-4">
                    {detail.calls.slice(0, 5).map((e, i) => (
                      <CallRow key={`${e.at}-${i}`} e={e} app={false} />
                    ))}
                  </div>
                </Section>
              )}

              <div className="flex flex-wrap items-center gap-2 pt-1">
                <Button variant="bordered" onClick={() => run(["index", id])}>
                  <RotateCw className="size-3.5" />
                  Refresh tools
                </Button>
                {app.running && (
                  <Button variant="bordered" onClick={() => run(["stop", id])}>
                    <Square className="size-3.5" />
                    Stop
                  </Button>
                )}
                {detail?.source && (
                  <span className="muted ml-auto truncate font-mono text-[11.5px]" title={detail.source}>
                    {detail.source}
                  </span>
                )}
              </div>
            </>
          )}

          {tab === "tools" && (
            <Tools id={id} tools={detail?.tools} mode={detail?.mode} broken={!!app.problem} reload={reload} />
          )}

          {tab === "skills" && (
            <>
              <Section title="Skills & notes" count={own ? own.skills.length + own.offered.length + 1 : undefined}>
                <div className="overflow-hidden rounded-2xl border border-divider bg-content1 divide-y divide-divider">
                  {!skills && <Skeleton rows={2} h="h-12" />}
                  {skills && (
                    <SkillLinkRow
                      icon={<FileText className="size-4" />}
                      name="Usage notes"
                      about={
                        own?.notes
                          ? `Personal instructions agents read before using ${appTitle}.`
                          : `Empty. Tell agents how you prefer to use ${appTitle}.`
                      }
                      tag={!own?.notes ? "Empty" : undefined}
                      dim={!own?.notes}
                      onClick={() => setEditingSkill(own?.app ?? id)}
                    />
                  )}
                  {own?.skills.map((s) => (
                    <SkillLinkRow
                      key={s.name}
                      icon={<BookOpen className="size-4" />}
                      name={s.name.split("/").pop()!}
                      about={s.about || "Markdown playbook read by agents on demand"}
                      onClick={() => setEditingSkill(s.name)}
                    />
                  ))}
                  {own?.offered.map((s) => (
                    <SkillLinkRow
                      key={s.name}
                      icon={<BookOpen className="size-4" />}
                      name={s.name.split("/").pop()!}
                      about={s.about}
                      tag="Built-in"
                      onClick={() => setEditingSkill(s.name)}
                    />
                  ))}
                  {own?.missing.map((m) => (
                    <div key={m} className="flex items-center gap-3 px-4 py-3.5">
                      <span className="grid size-8 shrink-0 place-items-center rounded-xl border border-dashed border-default-300 text-default-400">
                        <Download className="size-4" />
                      </span>
                      <div className="min-w-0 flex-1">
                        <div className="flex items-center gap-2">
                          <span className="truncate text-[13.5px] font-medium">{m.split("/").pop()}</span>
                          <Badge>Maker skill</Badge>
                        </div>
                        <p className="muted truncate">Available from its maker, not downloaded.</p>
                      </div>
                      <Button variant="bordered" size="sm" onClick={() => run(["skills", "add", m])}>
                        <Download className="size-3.5" />
                        Install
                      </Button>
                    </div>
                  ))}
                </div>
              </Section>

              {!!own?.missing.length && (
                <Button
                  variant="solid"
                  size="md"
                  onClick={async () => {
                    for (const m of own.missing) if (!(await run(["skills", "add", m])).ok) break;
                  }}
                >
                  <Download className="size-4" />
                  Install all maker skills
                </Button>
              )}
            </>
          )}

          {tab === "policy" && (detail ? <Policy app={app} detail={detail} /> : <Skeleton rows={4} />)}
        </div>
      </div>

      <ConfirmDialog
        open={remove}
        returnFocus={menuTrigger.current}
        onClose={() => setRemove(false)}
        title="Remove account?"
        action="Remove account"
        onConfirm={async () => {
          if ((await run(["remove", id])).ok) go("apps", true);
        }}
      >
        Remove {app.identity || app.alias || id} and its saved sign-in from gw? Agents will lose access to this account.
      </ConfirmDialog>
      <Dialog returnFocus={menuTrigger.current} open={adding} onClose={() => setAdding(false)} title="Add another account">
        <AddDialog preset={app.app} onClose={() => setAdding(false)} />
      </Dialog>
    </div>
  );
}

function Section({
  title,
  count,
  children,
  right,
}: {
  title: string;
  count?: number;
  children: React.ReactNode;
  right?: React.ReactNode;
}) {
  return (
    <section>
      <div className="mb-2.5 flex min-h-6 items-center gap-2 text-[14.5px] font-semibold tracking-tight">
        {title}
        {count !== undefined && <span className="text-[12.5px] font-normal text-default-400 tabular-nums">{count}</span>}
        <div className="ml-auto flex items-center gap-1">{right}</div>
      </div>
      {children}
    </section>
  );
}

function SkillLinkRow({
  icon,
  name,
  about,
  tag,
  dim,
  onClick,
}: {
  icon: React.ReactNode;
  name: string;
  about: string;
  tag?: string;
  dim?: boolean;
  onClick: () => void;
}) {
  return (
    <button
      onClick={onClick}
      className="group flex w-full items-center gap-3 px-4 py-3.5 text-left transition-colors hover:bg-default-100/60"
    >
      <span className="grid size-8 shrink-0 place-items-center rounded-xl bg-default-100 text-default-500">
        {icon}
      </span>
      <span className="min-w-0 flex-1">
        <span className="flex items-center gap-2">
          <span className="truncate text-[13.5px] font-medium">{name}</span>
          {tag && <Badge>{tag}</Badge>}
        </span>
        <span className={cn("muted mt-0.5 block truncate", dim && "text-default-400")}>{about}</span>
      </span>
      <ChevronRight className="size-4 shrink-0 text-default-400 transition-transform group-hover:translate-x-0.5 group-hover:text-foreground" />
    </button>
  );
}

function Tools({
  id,
  tools,
  mode,
  broken,
  reload,
}: {
  id: string;
  tools?: Tool[];
  mode?: keyof typeof MODE;
  broken: boolean;
  reload: () => Promise<void>;
}) {
  const [only, setOnly] = useState<Rule | "write" | null>(null);
  const [query, search] = useState("");
  const [active, expand] = useState("");
  const [all, setAll] = useState(false);
  const [pending, setPending] = useState<Record<string, Rule>>({});
  const [error, setError] = useState("");
  const [applying, setApplying] = useState(false);
  const [confirmFull, setConfirmFull] = useState(false);

  async function applyPreset(preset: "read" | "ask" | "full") {
    setApplying(true);
    setError("");
    try {
      for (const tool of tools ?? []) {
        const rule: Rule = preset === "full" || !tool.write ? "free" : preset === "read" ? "blocked" : "asks";
        await patch("/tool", { id, tool: tool.name, rule });
      }
    } catch (e) {
      setError((e as Error).message);
    } finally {
      await reload();
      setApplying(false);
    }
  }

  const list = (tools ?? []).map((t) => (pending[t.name] ? { ...t, rule: pending[t.name] } : t));
  const matching = list.filter(
    (t) =>
      (!only || (only === "write" ? t.write : t.rule === only)) &&
      (t.name + " " + t.about).toLowerCase().includes(query.toLowerCase()),
  );
  const shown = all ? matching : matching.slice(0, 8);

  const set = async (tool: string, rule: Rule) => {
    setError("");
    setPending((p) => ({ ...p, [tool]: rule }));
    try {
      await patch("/tool", { id, tool, rule });
      await reload();
    } catch (e) {
      setError((e as Error).message);
    } finally {
      setPending(({ [tool]: _, ...rest }) => rest);
    }
  };

  return (
    <div className="space-y-4">
      <section className="space-y-2.5 rounded-2xl border border-divider bg-default-50/70 p-4 dark:bg-content1">
        <ConfirmDialog
          open={confirmFull}
          onClose={() => setConfirmFull(false)}
          title="Allow full access?"
          action="Allow full access"
          onConfirm={() => applyPreset("full")}
        >
          All discovered tools for {id} will run without asking, including tools that change or delete data.
        </ConfirmDialog>
        <h3 className="text-[14px] font-semibold">Quick access preset</h3>
        <p className="muted">
          Apply a starting point to every discovered tool, then fine-tune individual tools below.
        </p>
        <div className="flex flex-wrap items-center gap-2 pt-0.5">
          {(
            [
              ["Read only", "Block writes; allow reads", "read"],
              ["Ask for writes", "Allow reads; ask before writes", "ask"],
              ["Full access", "Allow all tools", "full"],
            ] as const
          ).map(([label, description, preset]) => (
            <Button
              key={preset}
              variant="bordered"
              disabled={!tools?.length || applying}
              title={description}
              onClick={() => (preset === "full" ? setConfirmFull(true) : applyPreset(preset))}
            >
              {label}
            </Button>
          ))}
        </div>
        {applying && (
          <p role="status" className="muted">
            Applying access settings…
          </p>
        )}
      </section>

      <div className="flex flex-wrap items-center gap-2.5">
        <SearchInput value={query} onChange={search} placeholder="Search tools" ariaLabel="Search tools" />
        <div className="filters">
          {([null, "free", "asks", "blocked", "write"] as const).map((r, i) => (
            <button key={i} aria-pressed={only === r} onClick={() => setOnly(r)}>
              {["All", "Runs", "Asks", "Off", "Write"][i]}
            </button>
          ))}
        </div>
      </div>

      {!!tools?.length && !matching.length && <Empty>No matching tools.</Empty>}

      {(!tools || tools.length === 0 || matching.length > 0) && (
        <div className="overflow-hidden rounded-2xl border border-divider bg-content1">
          {!tools && <Skeleton rows={3} h="h-12" />}
          {tools?.length === 0 && (
            <div className="px-4 py-6 text-center text-[13px] text-default-500">
              {broken ? "Its tools show once the problem above is fixed." : "Not checked yet. Refresh tools from Overview."}
            </div>
          )}
          {shown.map((t) => (
            <div key={t.name} className="border-b border-divider px-4 last:border-b-0">
              <div className="line flex-wrap py-3.5">
                <div className="min-w-40 flex-1 max-sm:basis-full">
                  <div className="line">
                    <span className="truncate font-mono text-[13px] font-medium" title={t.name}>
                      {t.name}
                    </span>
                    {t.write && <Badge tone="warning">Write</Badge>}
                  </div>
                  <p className="muted mt-0.5 sm:truncate" title={t.about}>
                    {t.about}
                  </p>
                </div>
                {t.rule !== "blocked" && (
                  <Button
                    variant="bordered"
                    size="sm"
                    aria-expanded={active === t.name}
                    onClick={() => expand(active === t.name ? "" : t.name)}
                  >
                    {active === t.name ? "Close" : "Try"}
                  </Button>
                )}
                <RuleSwitch
                  tool={t}
                  onChange={(r) => {
                    if (!pending[t.name]) set(t.name, r);
                  }}
                />
              </div>
              {active === t.name && t.rule !== "blocked" && <Playground id={id} tool={t} />}
            </div>
          ))}
          {matching.length > shown.length && (
            <button
              onClick={() => setAll(true)}
              className="flex h-10 w-full items-center justify-center border-t border-divider font-mono text-[12px] text-default-500 transition-colors hover:bg-default-100 hover:text-foreground"
            >
              Show {matching.length - shown.length} more tools
            </button>
          )}
        </div>
      )}

      <p className={cn("text-[12px] leading-relaxed text-default-500", error && "text-danger-ink")}>
        {error || (
          <>
            Choose per tool: <span className="font-mono">runs</span>, <span className="font-mono">asks</span> you
            first, or <span className="font-mono">off</span> (hidden from agents). The dot marks the default:
            reading tools run, write tools follow the gateway's mode
            {mode ? (
              <>
                {" "}
                (now <span className="font-mono">{MODE[mode]}</span>)
              </>
            ) : null}
            , set in{" "}
            <button onClick={() => go("config")} className="underline underline-offset-2 hover:text-foreground">
              config
            </button>
            .
          </>
        )}
      </p>
    </div>
  );
}

/** Runs / asks / blocked, one click. The automatic choice is marked with a dot. */
function RuleSwitch({ tool, onChange }: { tool: Tool; onChange: (r: Rule) => void }) {
  return (
    <div role="radiogroup" aria-label={`${tool.name} may`} className="choice">
      {(["free", "asks", "blocked"] as const).map((r) => {
        const on = tool.rule === r;
        const why =
          r === tool.auto
            ? "default for this tool"
            : on && tool.by === "pattern"
              ? "set by a pattern in its rules"
              : on
                ? "set by you"
                : `click: ${RULES[r]}`;
        return (
          <button
            key={r}
            role="radio"
            aria-checked={on}
            title={`${RULES[r]} · ${why}`}
            onClick={() => !on && onChange(r)}
            className={cn(
              "relative w-[52px] justify-center",
              on ? RULE_ON[r] : "text-default-400 hover:text-foreground",
            )}
          >
            {RULE_SHORT[r]}
            {r === tool.auto && (
              <span className="absolute top-[3px] right-[5px] size-[3px] rounded-full bg-current opacity-60" />
            )}
          </button>
        );
      })}
    </div>
  );
}

function AppMetadata({ app }: { app: AppRow }) {
  const [name, setName] = useState(app.title ?? "");
  const [description, setDescription] = useState(app.about ?? "");
  const [icon, setIcon] = useState(app.icon_url ?? "");
  const [status, setStatus] = useState("");
  return (
    <form
      className="space-y-3"
      onChange={() => setStatus("")}
      onSubmit={async (e) => {
        e.preventDefault();
        setStatus("Saving…");
        try {
          await patch("/server", { id: app.id, display_name: name, description, icon_url: icon });
          await refreshAll();
          setStatus("Saved");
        } catch (e) {
          setStatus(String(e));
        }
      }}
    >
      <p className="muted">These details are shared by this app’s accounts. Clear a field to use its default.</p>
      <label className="block text-[13px] font-medium">
        App name
        <Input value={name} onChange={(e) => setName(e.target.value)} placeholder={app.app} />
      </label>
      <label className="block text-[13px] font-medium">
        Description
        <Input value={description} onChange={(e) => setDescription(e.target.value)} placeholder="What this app does" />
      </label>
      <label className="block text-[13px] font-medium">
        Icon URL
        <Input
          type="url"
          value={icon}
          onChange={(e) => setIcon(e.target.value)}
          placeholder="https://example.com/icon.png"
        />
      </label>
      <p className="muted text-[12px]">Use an HTTPS image URL. Your browser loads the image from that address.</p>
      <div className="line justify-end pt-1">
        <span
          role="status"
          className={cn(
            "inline-flex items-center gap-1 text-xs",
            status === "Saved" ? "text-success-ink" : "text-default-500",
          )}
        >
          {status === "Saved" && <Check className="size-3.5" />}
          {status}
        </span>
        <Button variant="solid" size="sm" disabled={status === "Saving…"}>
          <Save className="size-3.5" />
          Save details
        </Button>
      </div>
    </form>
  );
}

function Edit({ app, siblings }: { app: AppRow; siblings: AppRow[] }) {
  const [alias, rename] = useState(app.alias ?? "");
  const [identity, identify] = useState(app.identity ?? "");
  const [enabled, enable] = useState(app.enabled);
  const [primary, choose] = useState(app.default);
  const [status, notify] = useState("");
  const several = siblings.length > 1;
  return (
    <form
      className="space-y-4"
      onChange={() => notify("")}
      onSubmit={async (e) => {
        e.preventDefault();
        notify("Saving…");
        try {
          await patch("/server", { id: app.id, alias, identity, enabled, default: several ? primary : undefined });
          await refreshAll();
          notify("Saved");
        } catch (e) {
          notify(String(e));
        }
      }}
    >
      <div className="grid gap-3 sm:grid-cols-2">
        <label className="block text-[13px] font-medium">
          Alias
          <Input
            value={alias}
            onChange={(e) => rename(e.target.value.replace(/[^\w-]/g, ""))}
            placeholder="Work or personal"
          />
        </label>
        <label className="block text-[13px] font-medium">
          Identity
          <Input value={identity} onChange={(e) => identify(e.target.value)} placeholder="Email or workspace" />
        </label>
      </div>
      <Toggle
        label="Default account"
        hint="Use this account when no other account is named."
        disabled={!several}
        on={!several || primary}
        onChange={(v) => {
          choose(v);
          notify("");
        }}
      />
      <Toggle
        label="Enabled"
        hint="Allow agents to discover this account."
        on={enabled}
        onChange={(v) => {
          enable(v);
          notify("");
        }}
      />
      <div className="line justify-end pt-1">
        <span
          role="status"
          className={cn(
            "inline-flex items-center gap-1 text-xs",
            status === "Saved" ? "text-success-ink" : "text-default-500",
          )}
        >
          {status === "Saved" && <Check className="size-3.5" />}
          {status}
        </span>
        <Button variant="solid" size="sm" disabled={status === "Saving…"}>
          <Save className="size-3.5" />
          Save account
        </Button>
      </div>
    </form>
  );
}

function Toggle({
  label,
  hint,
  on,
  onChange,
  disabled,
}: {
  label: string;
  hint: string;
  on: boolean;
  onChange: (v: boolean) => void;
  disabled?: boolean;
}) {
  return (
    <div className="flex items-start gap-4">
      <div className="flex-1">
        <div className="text-[13px] font-medium">{label}</div>
        <p className="mt-0.5 text-[12px] text-default-500">{hint}</p>
      </div>
      <Switch label={label} on={on} onChange={onChange} disabled={disabled} />
    </div>
  );
}
