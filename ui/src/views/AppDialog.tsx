import { useState } from "react";
import { ArrowLeft, ChevronRight, Download, LogIn, Pencil, Plus, RotateCw, Square, Trash2, Wrench } from "lucide-react";
import { dotOf, fixOf, patch, refreshAll, useApi, type AppDetail, type AppRow, type Rule, type Skills, type State, type Tool } from "@/api";
import { useRun } from "@/run";
import { go } from "@/router";
import { cn } from "@/lib/utils";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Switch } from "@/components/ui/switch";
import { Dot, Skeleton } from "@/components/ui/section";
import { CallRow } from "./Activity";

const RULES = { free: "runs freely", asks: "asks you", blocked: "hidden from agents" } as const;
const RULE_SHORT = { free: "runs", asks: "asks", blocked: "off" } as const;
const MODE = { deny: "read-only", dialog: "ask me", off: "auto-accept" } as const;
const RULE_ON = {
  free: "bg-success/15 text-success-ink",
  asks: "bg-warning/15 text-warning-ink",
  blocked: "bg-danger/15 text-danger-ink",
} as const;

export default function AppDialog({ id, state, editing }: { id: string; state?: State; editing: boolean }) {
  const app = state?.apps.find((a) => a.id === id);
  if (state && !app) {
    return <div className="p-6 text-default-500">No app called <span className="font-mono text-foreground">{id}</span>.</div>;
  }
  return (
    <div key={editing ? "edit" : "view"} className="animate-view">
      {editing && app ? <Edit app={app} siblings={state!.apps.filter((a) => a.app === app.app)} /> : <View id={id} app={app} state={state} />}
    </div>
  );
}

function Head({ id, app, children }: { id: string; app?: AppRow; children?: React.ReactNode }) {
  return (
    <div className="flex items-start gap-3 px-6 pt-5 pr-14">
      <div className="pt-[7px]"><Dot tone={app ? dotOf(app) : "off"} /></div>
      <div className="min-w-0 flex-1">
        <div className="flex items-center gap-2">
          <span className="font-mono text-[15px] font-semibold">{id}</span>
          {app?.alias && <Badge tone="primary">{app.alias}</Badge>}
          {app?.default && app.accounts > 1 && <Badge tone="success">default</Badge>}
          {app?.title && <span className="text-default-500">{app.title}</span>}
        </div>
        {children}
      </div>
    </div>
  );
}

function View({ id, app, state }: { id: string; app?: AppRow; state?: State }) {
  const run = useRun();
  const { data: detail, reload } = useApi<AppDetail>(`/app?name=${id}`);
  const { data: skills } = useApi<Skills>("/skills");
  const [confirm, setConfirm] = useState(false);
  const fix = fixOf(app?.problem ?? null);
  const own = skills?.apps.find((a) => a.app === id || a.app === app?.app);
  const siblings = state?.apps.filter((a) => app && a.app === app.app) ?? [];

  return (
    <>
      <Head id={id} app={app}>
        <div className="mt-0.5 text-default-500">{app?.about}</div>
        <div className="mt-1.5 truncate font-mono text-[11.5px] text-default-400" title={detail?.source}>
          {detail ? (detail.local ? "$ " : "") + detail.source : " "}
        </div>
      </Head>

      <div className="mt-4 flex h-8 items-center gap-1 px-5">
        {confirm ? (
          <>
            <span className="mr-1 ml-1 font-mono text-[11.5px] text-danger-ink">remove {id} and its sign-in?</span>
            <Button variant="light" onClick={() => setConfirm(false)}>keep</Button>
            <Button variant="danger-flat" onClick={async () => {
              setConfirm(false);
              if ((await run(["remove", id])).ok) go("apps", true);
            }}>remove</Button>
          </>
        ) : (
          <>
            <Button variant="light" onClick={() => go(`apps/${id}/edit`)}><Pencil />edit</Button>
            <Button variant="light" onClick={() => run(["auth", id])}><LogIn />sign in again</Button>
            <Button variant="light" onClick={() => run(["index", id])}><RotateCw />refresh</Button>
            {app?.running && <Button variant="light" onClick={() => run(["stop", id])}><Square />stop</Button>}
            <span className="flex-1" />
            <Button variant="danger" onClick={() => setConfirm(true)}><Trash2 />remove</Button>
          </>
        )}
      </div>

      {app?.problem && (
        <div className="mx-6 mt-3 flex items-center gap-3 rounded-xl bg-danger/10 px-3 py-2">
          <span className="min-w-0 flex-1 font-mono text-[11.5px] text-danger-ink">{app.problem}</span>
          {fix && <Button variant="danger-flat" onClick={() => run(fix)}><Wrench />fix</Button>}
        </div>
      )}

      <div className="mt-4 space-y-5 border-t border-divider px-6 pt-4 pb-6">
        {app && (
          <Section title="accounts" count={siblings.length}>
            <div className="overflow-hidden rounded-xl bg-default-50 dark:bg-default-100/60">
              {siblings.map((s) => (
                <button
                  key={s.id}
                  onClick={() => s.id !== id && go(`apps/${s.id}`, true)}
                  className={cn("flex h-9 w-full items-center gap-2 border-b border-divider px-3 text-left last:border-b-0", s.id === id ? "cursor-default" : "hover:bg-default-100")}
                >
                  <Dot tone={dotOf(s)} />
                  <span className="font-mono text-[12.5px]">{s.id}</span>
                  {s.alias && <Badge tone="primary">{s.alias}</Badge>}
                  {s.id === id && <span className="text-[11px] text-default-400">this one</span>}
                  <span className="flex-1" />
                  {s.default && siblings.length > 1 && <Badge tone="success">default</Badge>}
                </button>
              ))}
            </div>
            <div className="mt-2 flex items-center gap-3 text-[12px] text-default-500">
              <span className="flex-1">
                {siblings.length > 1
                  ? siblings.some((s) => s.default)
                    ? "Agents use the default unless you name another, by its alias."
                    : "No default yet: agents will ask you which account to use."
                  : "Want a second account? Add it and give it an alias, like work."}
              </span>
              <Button variant="light" onClick={() => go(`apps/add/${app.app}`)}><Plus />account</Button>
            </div>
          </Section>
        )}

        <Section title="skills" count={own ? own.skills.length + own.offered.length + 1 : undefined}>
          <div className="overflow-hidden rounded-xl bg-default-50 dark:bg-default-100/60">
            {!skills && <Skeleton rows={2} h="h-9" />}
            {skills && <Link name="notes" about={own?.notes ? "Your notes on how to use it." : "Empty. Tell agents how you like it used."} dim={!own?.notes} to={`skills/${own?.app ?? id}`} />}
            {own?.skills.map((s) => <Link key={s.name} name={s.name.split("/").pop()!} about={s.about} to={`skills/${s.name}`} />)}
            {own?.offered.map((s) => <Link key={s.name} name={s.name.split("/").pop()!} about={s.about} tag="from the app" to={`skills/${s.name}`} />)}
            {own?.missing.map((m) => (
              <button key={m} onClick={() => run(["skills", "add", m])} className="flex h-9 w-full items-center gap-3 border-b border-divider px-3 text-left last:border-b-0 hover:bg-default-100">
                <span className="w-44 shrink-0 truncate font-mono text-[12px] text-default-400">{m.split("/").pop()}</span>
                <span className="flex-1 truncate text-[12px] text-default-400">From its maker, not downloaded.</span>
                <span className="flex items-center gap-1 text-[12px] text-primary"><Download className="size-3.5" />get</span>
              </button>
            ))}
          </div>
        </Section>

        {detail && detail.calls.length > 0 && (
          <Section title="recent calls" count={detail.calls.length}>
            <div className="overflow-hidden rounded-xl bg-default-50 dark:bg-default-100/60">
              {detail.calls.slice(0, 5).map((e, i) => <CallRow key={`${e.at}-${i}`} e={e} app={false} />)}
            </div>
          </Section>
        )}

        <Tools id={id} tools={detail?.tools} mode={detail?.mode} broken={!!app?.problem} reload={reload} />
      </div>
    </>
  );
}

function Section({ title, count, children, right }: { title: string; count?: number; children: React.ReactNode; right?: React.ReactNode }) {
  return (
    <section>
      <div className="mb-1.5 flex h-6 items-center gap-2 font-mono text-[11px] text-default-500">
        {title}{count !== undefined && <span className="text-default-400">{count}</span>}
        <div className="ml-auto flex items-center gap-1">{right}</div>
      </div>
      {children}
    </section>
  );
}

function Link({ name, about, tag, dim, to }: { name: string; about: string; tag?: string; dim?: boolean; to: string }) {
  return (
    <button onClick={() => go(to)} className="group flex h-9 w-full items-center gap-3 border-b border-divider px-3 text-left last:border-b-0 hover:bg-default-100">
      <span className="w-44 shrink-0 truncate font-mono text-[12px]">{name}</span>
      <span className={cn("min-w-0 flex-1 truncate text-[12px] text-default-500", dim && "text-default-400")}>{about}</span>
      {tag && <Badge>{tag}</Badge>}
      <ChevronRight className="size-3.5 shrink-0 text-default-300 transition-transform duration-200 group-hover:translate-x-0.5 group-hover:text-default-500" />
    </button>
  );
}

function Tools({ id, tools, mode, broken, reload }: { id: string; tools?: Tool[]; mode?: keyof typeof MODE; broken: boolean; reload: () => Promise<void> }) {
  const [only, setOnly] = useState<Rule | null>(null);
  const [all, setAll] = useState(false);
  // Shown at once while the change is saved.
  const [pending, setPending] = useState<Record<string, Rule>>({});
  const [error, setError] = useState("");
  const list = (tools ?? []).map((t) => (pending[t.name] ? { ...t, rule: pending[t.name] } : t));
  const count = (r: Rule) => list.filter((t) => t.rule === r).length;
  const matching = list.filter((t) => !only || t.rule === only);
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
    <Section
      title="tools"
      count={tools?.length}
      right={(["free", "asks", "blocked"] as const).filter((r) => count(r) > 0).map((r) => (
        <button
          key={r}
          onClick={() => setOnly(only === r ? null : r)}
          className={cn("h-6 rounded-lg px-2 font-mono text-[11px] text-default-500 transition-colors hover:text-foreground", only === r && "bg-default-200/70 text-foreground")}
        >
          {RULES[r]} {count(r)}
        </button>
      ))}
    >
      <div className="overflow-hidden rounded-xl bg-default-50 dark:bg-default-100/60">
        {!tools && <Skeleton rows={3} h="h-9" />}
        {tools?.length === 0 && (
          <div className="px-3 py-4 text-center text-[12px] text-default-500">
            {broken ? "Its tools show once the problem above is fixed." : "Not checked yet. Press refresh above."}
          </div>
        )}
        {shown.map((t) => (
          <div key={t.name} className="flex h-9 items-center gap-3 border-b border-divider px-3 last:border-b-0">
            <span className="w-52 shrink-0 truncate font-mono text-[12px]" title={t.name}>{t.name}</span>
            {t.write && <Badge title="Can send, change or delete">write</Badge>}
            <span className="min-w-0 flex-1 truncate text-[12px] text-default-500" title={t.about}>{t.about}</span>
            <RuleSwitch tool={t} onChange={(r) => set(t.name, r)} />
          </div>
        ))}
        {matching.length > shown.length && (
          <button onClick={() => setAll(true)} className="flex h-9 w-full items-center justify-center font-mono text-[11.5px] text-default-500 hover:bg-default-100 hover:text-foreground">
            show {matching.length - shown.length} more
          </button>
        )}
      </div>
      <p className={cn("mt-2 text-[12px] text-default-500", error && "text-danger-ink")}>
        {error || (
          <>
            Choose per tool: <span className="font-mono">runs</span>, <span className="font-mono">asks</span> you first, or{" "}
            <span className="font-mono">off</span> (hidden from agents). The dot marks the default: reading tools run, write tools follow
            the gateway's mode{mode ? <> (now <span className="font-mono">{MODE[mode]}</span>)</> : null}, set in{" "}
            <button onClick={() => go("config")} className="underline underline-offset-2 hover:text-foreground">config</button>.
          </>
        )}
      </p>
    </Section>
  );
}

/** Runs / asks / blocked, one click. The automatic choice is marked with a dot. */
function RuleSwitch({ tool, onChange }: { tool: Tool; onChange: (r: Rule) => void }) {
  return (
    <div role="radiogroup" aria-label={`${tool.name} may`} className="flex shrink-0 items-center rounded-full bg-default-100 p-0.5 dark:bg-default-200/50">
      {(["free", "asks", "blocked"] as const).map((r) => {
        const on = tool.rule === r;
        const why = r === tool.auto ? "default for this tool" : on && tool.by === "pattern" ? "set by a pattern in its rules" : on ? "set by you" : `click: ${RULES[r]}`;
        return (
          <button
            key={r}
            role="radio"
            aria-checked={on}
            title={`${RULES[r]} · ${why}`}
            onClick={() => !on && onChange(r)}
            className={cn(
              "relative h-5 w-[54px] rounded-full font-mono text-[11px] leading-none transition-colors duration-150",
              on ? RULE_ON[r] : "text-default-400 hover:text-foreground",
            )}
          >
            {RULE_SHORT[r]}
            {r === tool.auto && <span className="absolute top-[3px] right-[5px] size-[3px] rounded-full bg-current opacity-60" />}
          </button>
        );
      })}
    </div>
  );
}

const join = (xs: string[]) => xs.join(", ");
const split = (s: string) => s.split(",").map((x) => x.trim()).filter(Boolean);

function Edit({ app, siblings }: { app: AppRow; siblings: AppRow[] }) {
  const { data: detail } = useApi<AppDetail>(`/app?name=${app.id}`);
  const [alias, setAlias] = useState(app.alias ?? "");
  const [isDefault, setDefault] = useState(app.default);
  const [enabled, setEnabled] = useState(app.enabled);
  const [rules, setRules] = useState<{ allow: string; confirm: string; deny: string } | null>(null);
  const [error, setError] = useState("");
  const [saving, setSaving] = useState(false);
  const r = rules ?? (detail ? { allow: join(detail.allow), confirm: join(detail.confirm), deny: join(detail.deny) } : null);
  const several = siblings.length > 1;

  const save = async () => {
    setSaving(true);
    setError("");
    try {
      await patch("/server", {
        id: app.id,
        alias,
        enabled,
        default: several ? isDefault : undefined,
        ...(r && { allow: split(r.allow), confirm: split(r.confirm), deny: split(r.deny) }),
      });
      await refreshAll();
      go(`apps/${app.id}`, true);
    } catch (e) {
      setError((e as Error).message);
    } finally {
      setSaving(false);
    }
  };

  return (
    <form onSubmit={(e) => { e.preventDefault(); save(); }}>
      <div className="flex items-center gap-2 px-5 pt-4 pr-14">
        <Button type="button" variant="light" size="icon" onClick={() => go(`apps/${app.id}`, true)} aria-label="back"><ArrowLeft /></Button>
        <span className="font-mono text-[14px] font-semibold">{app.id}</span>
        <span className="text-default-500">settings</span>
      </div>

      <div className="space-y-5 px-6 pt-5 pb-2">
        <Field label="Alias" hint={<>What you call this account. Say <span className="font-mono">"use my {alias || "work"} {app.app}"</span> and agents pick it.</>}>
          <Input value={alias} onChange={(e) => setAlias(e.target.value.replace(/[^\w-]/g, ""))} placeholder="work, personal, …" className="max-w-56 font-mono text-[12.5px]" autoFocus />
        </Field>

        <Toggle
          label="Default account"
          hint={several
            ? `Used when you don't say which ${app.app} account. ${isDefault ? "" : siblings.some((s) => s.default && s.id !== app.id) ? `Now: ${siblings.find((s) => s.default)!.id}.` : "None yet, so agents ask."}`
            : `It's your only ${app.app} account, so it's always used.`}
          on={several ? isDefault : true}
          onChange={setDefault}
          disabled={!several}
        />

        <Toggle label="On" hint="Off hides it from agents without removing its sign-in." on={enabled} onChange={setEnabled} />

        <div>
          <div className="mb-2 text-[12.5px] font-medium">Rules</div>
          <p className="mb-3 text-[12px] text-default-500">Tool names, separated by commas. <span className="font-mono">*</span> matches anything, like <span className="font-mono">get_*</span>. A tool's own name beats a pattern. Single tools are quicker to set from the list on the app's page.</p>
          <div className="space-y-2">
            {([["allow", "Runs without asking", "success"], ["confirm", "Always asks", "warning"], ["deny", "Off (hidden from agents)", "danger"]] as const).map(([key, label, tone]) => (
              <div key={key} className="flex items-center gap-3">
                <Badge tone={tone} className="w-[140px] justify-center">{label}</Badge>
                <Input
                  value={r?.[key] ?? ""}
                  disabled={!r}
                  onChange={(e) => setRules({ ...r!, [key]: e.target.value })}
                  placeholder="none"
                  className="h-8 font-mono text-[12px]"
                />
              </div>
            ))}
          </div>
        </div>
      </div>

      <div className="mt-3 flex items-center gap-2 border-t border-divider px-6 py-3.5">
        <button type="button" onClick={() => go("config")} className="text-[12px] text-default-500 hover:text-foreground">Everything else is in config.toml</button>
        <span className={cn("ml-auto truncate text-[12px] text-danger-ink", !error && "invisible")}>{error || "."}</span>
        <Button type="button" variant="light" size="md" onClick={() => go(`apps/${app.id}`, true)}>Cancel</Button>
        <Button type="submit" variant="solid" size="md" disabled={saving}>Save</Button>
      </div>
    </form>
  );
}

function Field({ label, hint, children }: { label: string; hint: React.ReactNode; children: React.ReactNode }) {
  return (
    <div>
      <div className="mb-1.5 text-[12.5px] font-medium">{label}</div>
      {children}
      <p className="mt-1.5 text-[12px] text-default-500">{hint}</p>
    </div>
  );
}

function Toggle({ label, hint, on, onChange, disabled }: { label: string; hint: string; on: boolean; onChange: (v: boolean) => void; disabled?: boolean }) {
  return (
    <div className="flex items-start gap-4">
      <div className="flex-1">
        <div className="text-[12.5px] font-medium">{label}</div>
        <p className="mt-0.5 text-[12px] text-default-500">{hint}</p>
      </div>
      <Switch on={on} onChange={onChange} disabled={disabled} />
    </div>
  );
}
