import { DropdownMenu as Menu } from "radix-ui";
import { Dialog, ConfirmDialog } from "@/components/ui/dialog";
import { Select } from "@/components/ui/select";
import AddDialog from "./AddDialog";
import { useRef, useState } from "react";
import { BookOpen, Ellipsis, ChevronRight, Download, FileText, Plus, RotateCw, Square, Trash2, Wrench } from "lucide-react";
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
import { Input } from "@/components/ui/input";
import { Switch } from "@/components/ui/switch";
import { Skeleton } from "@/components/ui/section";
import AppIcon from "@/components/AppIcon";
import { Reconnect, Status } from "./Shared";
import Playground from "./Playground";
import Policy from "./Policy";
import { CallRow } from "./Activity";

const RULES = { free: "runs freely", asks: "asks you", blocked: "hidden from agents" } as const;
const RULE_SHORT = { free: "runs", asks: "asks", blocked: "off" } as const;
const MODE = { deny: "read-only", dialog: "ask me", off: "auto-accept" } as const;
const RULE_ON = {
  free: "bg-success/15 text-success-ink",
  asks: "bg-warning/15 text-warning-ink",
  blocked: "bg-danger/15 text-danger-ink",
} as const;

const tabs = ["Overview", "Tools & Playground", "Skills & Notes", "Auth & Policy"];
export default function AppDialog({ id, state }: { id: string; state?: State }) {
  const [tab, setTab] = useState(0);
  const menuTrigger = useRef<HTMLButtonElement>(null);
  const [remove, setRemove] = useState(false);
  const [adding, setAdding] = useState(false);
  const run = useRun();
  const app = state?.apps.find((a) => a.id === id);
  const { data: detail, reload, error } = useApi<AppDetail>("/app?name=" + encodeURIComponent(id));
  const { data: skills } = useApi<Skills>("/skills");
  if (!app || !state) return state ? <p className="p-6">Account unavailable.</p> : <Skeleton rows={4} />;
  const siblings = state.apps.filter((a) => a.app === app.app);
  const own = skills?.apps.find((a) => a.app === id) ?? skills?.apps.find((a) => a.app === app.app);
  const fix = fixOf(app.problem);
  return (
    <div className="space-y-6">
      <button className="line text-default-500 hover:text-foreground md:absolute md:top-6 md:left-8" onClick={() => go("apps")}>
        Apps <ChevronRight className="size-4" /> <span className="text-foreground">{app.title || app.app}</span>
      </button>
      <div className="line flex-wrap max-sm:gap-y-4 [&>span:first-child]:size-16 [&>span:first-child]:rounded-2xl">
        <AppIcon name={app.app} url={app.icon_url} />
        <div className="min-w-40 flex-1 max-sm:basis-[70%]">
          <h2 className="truncate text-xl font-medium">{app.title || app.app}</h2>
          <p className="muted">{app.about || app.app}</p>
        </div>
        {app.community && <Badge tone="warning">Community</Badge>}
        <Status rows={[app]} />
        <Reconnect app={app} />
        <Menu.Root>
          <Menu.Trigger asChild>
            <Button ref={menuTrigger} variant="light" size="icon" aria-label="Account actions" className="data-[state=open]:bg-default-200"><Ellipsis /></Button>
          </Menu.Trigger>
          <Menu.Portal>
            <Menu.Content align="end" sideOffset={5} collisionPadding={10} className="popup min-w-48">
              <Menu.Label className="max-w-60 truncate px-3 py-2 text-xs text-default-500">{app.identity || app.alias || id}</Menu.Label>
              <Menu.Item className="menu-item" onSelect={() => setAdding(true)}><Plus className="size-4" />Add account</Menu.Item>
              <Menu.Separator className="my-1 border-t border-divider" />
              <Menu.Item className="menu-item text-danger-ink data-highlighted:bg-danger/10" onSelect={() => setRemove(true)}>
                <Trash2 className="size-4" />Remove account
              </Menu.Item>
            </Menu.Content>
          </Menu.Portal>
        </Menu.Root>
        <ConfirmDialog open={remove} returnFocus={menuTrigger.current} onClose={() => setRemove(false)} title="Remove account?" action="Remove account"
          onConfirm={async () => { if ((await run(["remove", id])).ok) go("apps", true); }}>
          Remove {app.identity || app.alias || id} and its saved sign-in from gw? Agents will lose access to this account.
        </ConfirmDialog>
        <Dialog returnFocus={menuTrigger.current} open={adding} onClose={() => setAdding(false)} title="Add another account">
          <AddDialog preset={app.app} onClose={() => setAdding(false)} />
        </Dialog>
      </div>
      {(app.problem || app.auth_warning) && (
        <div className="notice">
          {app.problem || app.auth_warning}
          {fix && (
            <Button onClick={() => run(fix)}>
              <Wrench />
              Fix
            </Button>
          )}
        </div>
      )}
      <div className="segments sticky top-0 z-10 w-full bg-background py-2 max-sm:justify-between">
        {tabs.map((t, i) => (
          <button
            key={t}
            aria-pressed={tab === i}
            onClick={() => {
              setTab(i);
              window.scrollTo(0, 0);
            }}
          >
            <span className="max-sm:hidden">{t}</span>
            <span className="sm:hidden">{["Overview", "Tools", "Skills", "Policy"][i]}</span>
          </button>
        ))}
      </div>
      {tab !== 0 && siblings.length > 1 && (
        <label className="line text-default-500">
          Account
          <Select label="Account" value={id} onChange={value => go("apps/" + value, true)}
            options={siblings.map(s => [s.id, s.identity || s.alias || s.id])} />
        </label>
      )}
      {error && <p role="alert">{error.message}</p>}
      <div key={id} className="space-y-5">
        {tab === 0 && (
          <>
            
            <Section title="Connected accounts">
              <div className="border-t border-divider">
                {siblings.map((s, i) => (
                  <button key={s.id} aria-pressed={s.id === id}
                    onClick={() => { go("apps/" + s.id, true); }}
                    className="flex min-h-16 w-full items-center gap-3 border-b border-divider py-3 text-left hover:bg-default-100/60">
                    <span className={cn("grid size-9 shrink-0 place-items-center rounded-full text-lg text-white", i % 2 ? "bg-orange-700" : "bg-orange-600")}>
                      {(s.identity || s.alias || s.id)[0]}
                    </span>
                    <span className="min-w-0 flex-1">
                      <span className="block truncate font-medium">{s.identity || s.alias || s.id}</span>
                      <span className="block truncate text-default-500">{s.identity ? s.alias || s.id : s.app}{s.default && " (Default)"}{!s.enabled && " · Disabled"}</span>
                    </span>
                    {s.id === id ? <span className="text-xs text-default-500">Selected</span> : <ChevronRight className="size-4 text-default-400" />}
                  </button>
                ))}
                <button className="line min-h-16 w-full hover:bg-default-100" onClick={() => setAdding(true)}>
                  <span className="grid size-9 place-items-center rounded-full bg-default-100"><Plus className="size-4" /></span>
                  Connect another account
                </button>
              </div>
            </Section>
            <Section title="About">
              <dl>
                {Object.entries({Category: app.category, Authentication: app.auth_kind === "oauth" ? "OAuth" : app.auth_kind, Tools: app.tools ?? "Not indexed", Skills: app.skills}).map(([label, value]) => (
                  <div key={label} className="grid grid-cols-[minmax(125px,26%)_minmax(0,1fr)] break-words border-t border-divider py-5">
                    <dt className="text-default-500">{label}</dt><dd>{value || (value === 0 ? 0 : "—")}</dd>
                  </div>
                ))}
              </dl>
            </Section>
            <details className="border-y border-divider py-4">
              <summary className="cursor-pointer font-medium">Edit app details</summary>
              <div className="pt-4"><AppMetadata app={app} /></div>
            </details>
            <details className="pb-4">
              <summary className="cursor-pointer font-medium">Account settings · {app.alias || id}</summary>
              <div className="border-t border-divider pt-4"><Edit app={app} siblings={siblings} /></div>
            </details>

            {detail && detail.calls.length > 0 && (
              <Section title="Recent calls" count={detail.calls.length}>
                <div className="border-y border-divider">
                  {detail.calls.slice(0, 5).map((e, i) => (
                    <CallRow key={`${e.at}-${i}`} e={e} app={false} />
                  ))}
                </div>
              </Section>
            )}

            <div className="line flex-wrap">
              <Button variant="bordered" onClick={() => run(["index", id])}>
                <RotateCw />
                Refresh tools
              </Button>
              {app.running && (
                <Button variant="bordered" onClick={() => run(["stop", id])}>
                  <Square />
                  Stop
                </Button>
              )}
              <span className="muted truncate" title={detail?.source}>
                {detail?.source}
              </span>
            </div>
          </>
        )}
        {tab === 1 && (
          <Tools id={id} tools={detail?.tools} mode={detail?.mode} broken={!!app.problem} reload={reload} />
        )}
        {tab === 2 && (
          <>
            <Section title="Skills & notes" count={own ? own.skills.length + own.offered.length + 1 : undefined}>
              <div className="divide-y divide-divider border-y border-divider">
                {!skills && <Skeleton rows={2} h="h-9" />}
                {skills && (
                  <Link
                    icon={<FileText className="size-4" />}
                    name="Usage notes"
                    about={
                      own?.notes
                        ? `Personal instructions agents read before using ${app.title || app.app}.`
                        : `Empty. Tell agents how you prefer to use ${app.title || app.app}.`
                    }
                    tag={!own?.notes ? "Empty" : undefined}
                    dim={!own?.notes}
                    to={`skills/${own?.app ?? id}`}
                  />
                )}
                {own?.skills.map((s) => (
                  <Link
                    key={s.name}
                    icon={<BookOpen className="size-4" />}
                    name={s.name.split("/").pop()!}
                    about={s.about || "Markdown playbook read by agents on demand"}
                    to={`skills/${s.name}`}
                  />
                ))}
                {own?.offered.map((s) => (
                  <Link
                    key={s.name}
                    icon={<BookOpen className="size-4" />}
                    name={s.name.split("/").pop()!}
                    about={s.about}
                    tag="Built-in"
                    to={`skills/${s.name}`}
                  />
                ))}
                {own?.missing.map((m) => (
                  <div key={m} className="flex items-center gap-3 py-3.5">
                    <span className="grid size-8 shrink-0 place-items-center rounded-lg border border-dashed border-default-300 text-default-400">
                      <Download className="size-4" />
                    </span>
                    <div className="min-w-0 flex-1">
                      <div className="flex items-center gap-2">
                        <span className="truncate text-[14px] font-medium">{m.split("/").pop()}</span>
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
                Install all maker skills
              </Button>
            )}
          </>
        )}
        {tab === 3 && (detail ? <Policy app={app} detail={detail} /> : <Skeleton rows={4} />)}
      </div>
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
      <div className="mb-3 flex min-h-6 items-center gap-2 font-medium text-[16px]">
        {title}
        {count !== undefined && <span className="text-default-400">{count}</span>}
        <div className="ml-auto flex items-center gap-1">{right}</div>
      </div>
      {children}
    </section>
  );
}

function Link({
  icon,
  name,
  about,
  tag,
  dim,
  to,
}: {
  icon: React.ReactNode;
  name: string;
  about: string;
  tag?: string;
  dim?: boolean;
  to: string;
}) {
  return (
    <button
      onClick={() => go(to)}
      className="group flex w-full items-center gap-3 py-3.5 text-left transition-colors hover:bg-default-100/50"
    >
      <span className="grid size-8 shrink-0 place-items-center rounded-lg bg-default-100 text-default-500">
        {icon}
      </span>
      <span className="min-w-0 flex-1">
        <span className="flex items-center gap-2">
          <span className="truncate text-[14px] font-medium">{name}</span>
          {tag && <Badge>{tag}</Badge>}
        </span>
        <span className={cn("muted mt-0.5 block truncate", dim && "text-default-400")}>{about}</span>
      </span>
      <ChevronRight className="size-4 shrink-0 text-default-400 group-hover:text-foreground" />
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
  const [query, search] = useState(""),
    [active, expand] = useState("");
  const [all, setAll] = useState(false);
  // Shown at once while the change is saved.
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
    } catch (e) { setError((e as Error).message); }
    finally { await reload(); setApplying(false); }
  }
  const list = (tools ?? []).map((t) => (pending[t.name] ? { ...t, rule: pending[t.name] } : t));
  const matching = list.filter(
    (t) =>
      (!only || (only === "write" ? t.write : t.rule === only)) &&
      (t.name + " " + t.about).toLowerCase().includes(query.toLowerCase()),
  );
  const shown = all ? matching : matching.slice(0, 6);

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
    <div className="space-y-3">
      <section className="space-y-2 border-b border-divider pb-4">
        <ConfirmDialog open={confirmFull} onClose={() => setConfirmFull(false)} title="Allow full access?" action="Allow full access" onConfirm={() => applyPreset("full")}>
          All discovered tools for {id} will run without asking, including tools that change or delete data.
        </ConfirmDialog>
        <h3 className="font-medium">Tool access</h3>
        <p className="muted">Apply a starting point to every discovered tool, then adjust individual tools below. Write access is based on the server’s tool classification.</p>
        <div className="flex flex-wrap gap-2">
          {([
            ["Read only", "Block writes; allow reads", "read"],
            ["Ask for writes", "Allow reads; ask before writes", "ask"],
            ["Full access", "Allow all tools", "full"],
          ] as const).map(([label, description, preset]) => (
            <Button key={preset} variant="bordered" disabled={!tools?.length || applying} title={description} onClick={() => preset === "full" ? setConfirmFull(true) : applyPreset(preset)}>{label}</Button>
          ))}
          <span className="self-center text-xs text-default-500">Custom: choose per tool below</span>
        </div>
        {applying && <p role="status" className="muted">Applying access settings…</p>}
      </section>
      <Input placeholder="Search tools" value={query} onChange={(e) => search(e.target.value)} />
      <div className="filters">
        {([null, "free", "asks", "blocked", "write"] as const).map((r, i) => (
          <button key={i} aria-pressed={only === r} onClick={() => setOnly(r)}>
            {["All", "Runs", "Asks", "Off", "Write"][i]}
          </button>
        ))}
      </div>
      {!!tools?.length && !matching.length && <p className="muted">No matching tools.</p>}
      <div className="border-y border-divider">
        {!tools && <Skeleton rows={3} h="h-9" />}
        {tools?.length === 0 && (
          <div className="px-3 py-4 text-center text-[12px] text-default-500">
            {broken
              ? "Its tools show once the problem above is fixed."
              : "Not checked yet. Refresh tools from Overview."}
          </div>
        )}
        {shown.map((t) => (
          <div key={t.name} className="border-b border-divider last:border-b-0">
            <div className="line flex-wrap py-4">
              <div className="min-w-40 flex-1 max-sm:basis-full">
                <div className="line">
                  <span className="truncate font-mono text-sm" title={t.name}>
                    {t.name}
                  </span>
                  {t.write && <Badge>Write</Badge>}
                </div>
                <p className="muted sm:truncate" title={t.about}>
                  {t.about}
                </p>
              </div>
              {t.rule !== "blocked" && (
                <Button
                  variant="bordered"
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
            className="flex h-9 w-full items-center justify-center font-mono text-[11.5px] text-default-500 hover:bg-default-100 hover:text-foreground"
          >
            show {matching.length - shown.length} more
          </button>
        )}
      </div>
      <p className={cn("mt-2 text-[12px] text-default-500", error && "text-danger-ink")}>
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
    <div
      role="radiogroup"
      aria-label={`${tool.name} may`}
      className="choice"
    >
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
              "relative w-[54px] justify-center",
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
    <form className="space-y-3" onChange={() => setStatus("")} onSubmit={async (e) => {
      e.preventDefault(); setStatus("Saving…");
      try {
        await patch("/server", { id: app.id, display_name: name, description, icon_url: icon });
        await refreshAll(); setStatus("Saved");
      } catch (e) { setStatus(String(e)); }
    }}>
      <p className="muted">These details are shared by this app’s accounts. Clear a field to use its default.</p>
      <label className="block text-sm">App name<Input value={name} onChange={(e) => setName(e.target.value)} placeholder={app.app} /></label>
      <label className="block text-sm">Description<Input value={description} onChange={(e) => setDescription(e.target.value)} placeholder="What this app does" /></label>
      <label className="block text-sm">Icon URL<Input type="url" value={icon} onChange={(e) => setIcon(e.target.value)} placeholder="https://example.com/icon.png" /></label>
      <p className="muted">Use an HTTPS image URL. Your browser loads the image from that address.</p>
      <div className="line justify-end"><span role="status">{status}</span><Button variant="solid" disabled={status === "Saving…"}>Save app details</Button></div>
    </form>
  );
}

function Edit({ app, siblings }: { app: AppRow; siblings: AppRow[] }) {
  const [alias, rename] = useState(app.alias ?? ""),
    [identity, identify] = useState(app.identity ?? "");
  const [enabled, enable] = useState(app.enabled),
    [primary, choose] = useState(app.default);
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
        <label>
          Alias
          <Input
            value={alias}
            onChange={(e) => rename(e.target.value.replace(/[^\w-]/g, ""))}
            placeholder="Work or personal"
          />
        </label>
        <label>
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
      <div className="line justify-end">
        <span role="status">{status}</span>
        <Button variant="solid" size="md" disabled={status === "Saving…"}>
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
        <div className="text-[12.5px] font-medium">{label}</div>
        <p className="mt-0.5 text-[12px] text-default-500">{hint}</p>
      </div>
      <Switch label={label} on={on} onChange={onChange} disabled={disabled} />
    </div>
  );
}
