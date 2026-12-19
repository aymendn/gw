import { useEffect, useRef, useState } from "react";
import { AlertTriangle, Check, ChevronRight, Code2, KeyRound, Plus, Save, SlidersHorizontal, X } from "lucide-react";
import {
  api,
  dotOf,
  patch,
  put,
  refreshAll,
  setCached,
  useApi,
  type ConfirmMode,
  type Settings,
  type State,
  type UseWhen,
} from "@/api";
import { cn } from "@/lib/utils";
import { go, useRoute } from "@/router";
import { Card, Dot, Label } from "@/components/ui/section";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Segmented } from "@/components/ui/segmented";
import { Switch } from "@/components/ui/switch";
import { Code } from "@/components/code";
import { Dialog } from "@/components/ui/dialog";
import Keys from "./Keys";

type Tab = "keys" | "code" | "configuration";

export default function Config({ secrets }: { secrets: boolean }) {
  const route = useRoute();
  const tab: Tab = secrets || route[1] === "keys" ? "keys" : route[1] === "code" ? "code" : "configuration";
  const { data } = useApi<{ text: string }>("/config");
  const { data: settings } = useApi<Settings>("/settings");
  const { data: state } = useApi<State>("/state");
  const { data: keys } = useApi<string[]>("/keys");
  const [text, setText] = useState<string | null>(data?.text ?? null);
  const [savedText, setSavedText] = useState<string | null>(data?.text ?? null);
  const [status, setStatus] = useState("");
  const [version, setVersion] = useState(0);
  const [newPath, setNewPath] = useState("");
  const [idleInput, setIdleInput] = useState("");
  const [exitInput, setExitInput] = useState("");
  const [confirmingAuto, setConfirmingAuto] = useState(false);
  const dirty = useRef(false);
  const latest = useRef("");
  const known = useRef({ servers: [] as string[], keys: [] as string[] });
  known.current = { servers: state?.apps.map((a) => a.id) ?? [], keys: keys ?? [] };

  useEffect(() => {
    if (text === null && data) {
      setText(data.text);
      setSavedText(data.text);
      latest.current = data.text;
    }
  }, [data, text]);

  useEffect(() => {
    if (settings) {
      setIdleInput(String(settings.idle_minutes));
      setExitInput(String(settings.exit_minutes));
    }
  }, [settings?.idle_minutes, settings?.exit_minutes]);

  const syncFromDisk = async () => {
    const [freshConfig, freshSettings] = await Promise.all([
      api<{ text: string }>("/config"),
      api<Settings>("/settings"),
    ]);
    setCached("/config", freshConfig);
    setCached("/settings", freshSettings);
    setText(freshConfig.text);
    setSavedText(freshConfig.text);
    latest.current = freshConfig.text;
    dirty.current = false;
    setVersion((v) => v + 1);
    refreshAll();
  };

  const save = async () => {
    const value = latest.current;
    setStatus("saving");
    try {
      await put("/config", { text: value });
      dirty.current = false;
      setSavedText(value);
      setCached("/config", { text: value });
      setStatus("saved");
      await refreshAll();
    } catch (e) {
      const raw = (e as Error).message;
      const m = raw.match(/line (\d+), column \d+[\s\S]*\^\s*([^|]+?)\s*$/);
      setStatus(`not saved · ${m ? `line ${m[1]}: ${m[2]}` : raw}`);
    }
  };

  const switchTab = async (next: Tab) => {
    if (next === tab) return;
    if (tab === "code" && dirty.current) {
      await save();
      if (dirty.current) return;
    }
    go(next === "configuration" ? "config" : "config/" + next);
  };

  const updateSettings = async (change: Partial<Settings>) => {
    if (settings) setCached("/settings", { ...settings, ...change });
    if (change.use_when && state) setCached("/state", { ...state, use_when: change.use_when });
    try {
      await patch("/settings", change);
      await syncFromDisk();
      setStatus("saved");
    } catch (e) {
      setStatus((e as Error).message);
      await refreshAll();
    }
  };

  const toggleApp = async (id: string, enabled: boolean) => {
    if (state) {
      setCached("/state", {
        ...state,
        apps: state.apps.map((a) => (a.id === id ? { ...a, enabled } : a)),
      });
    }
    try {
      await patch("/server", { id, enabled });
      await syncFromDisk();
      setStatus("saved");
    } catch (e) {
      setStatus((e as Error).message);
      await refreshAll();
    }
  };

  const commitNumber = (field: "idle_minutes" | "exit_minutes", raw: string) => {
    const parsed = Number.parseInt(raw, 10);
    if (!Number.isFinite(parsed) || parsed < 0) {
      if (settings) {
        if (field === "idle_minutes") setIdleInput(String(settings.idle_minutes));
        else setExitInput(String(settings.exit_minutes));
      }
      return;
    }
    if (settings && settings[field] === parsed) return;
    updateSettings({ [field]: parsed });
  };

  const addPath = () => {
    const trimmed = newPath.trim();
    if (!trimmed) return;
    const current = settings?.path ?? [];
    if (current.includes(trimmed)) {
      setNewPath("");
      return;
    }
    setNewPath("");
    updateSettings({ path: [...current, trimmed] });
  };

  const removePath = (item: string) => {
    const current = settings?.path ?? [];
    updateSettings({ path: current.filter((p) => p !== item) });
  };

  const useWhen: UseWhen = settings?.use_when ?? state?.use_when ?? "asked";
  const confirmMode: ConfirmMode = settings?.confirm ?? "deny";
  const paths = settings?.path ?? [];
  const codeDirty = text !== null && savedText !== null && text !== savedText;

  return (
    <div className="space-y-6">
      <div className="flex flex-wrap items-center gap-3">
        <Segmented
          id="config-tabs"
          aria-label="Config view"
          value={tab}
          onChange={switchTab}
          options={[
            { value: "configuration", label: "Configuration", icon: <SlidersHorizontal /> },
            { value: "code", label: "Code", icon: <Code2 /> },
            { value: "keys", label: "Secrets", icon: <KeyRound /> },
          ]}
        />
        <span
          className={cn(
            "ml-auto inline-flex items-center gap-1.5 truncate text-xs text-default-400",
            status === "saved" && "text-success-ink",
            status && status !== "saved" && status !== "saving" && "text-warning-ink",
          )}
          title={status}
        >
          {status === "saved" && <Check className="size-3.5" />}
          {status}
        </span>
      </div>

      {tab === "keys" ? (
        <Keys />
      ) : tab === "code" ? (
        <Card className="flex h-[max(420px,calc(100dvh-290px))] min-h-80 flex-col">
          <div className="flex h-11 shrink-0 items-center justify-between gap-3 border-b border-divider bg-default-50/70 px-4 dark:bg-default-50/40">
            <span className="font-mono text-[12px]">
              <span className="text-default-500">~/.gw/</span>config.toml
            </span>
            <div className="flex items-center gap-2">
              {codeDirty && (
                <span className="inline-flex items-center gap-1.5 text-xs text-warning-ink">
                  <span className="size-1.5 rounded-full bg-warning" />
                  Unsaved
                </span>
              )}
              <Button
                variant={codeDirty ? "solid" : "bordered"}
                size="sm"
                disabled={!codeDirty || status === "saving"}
                onClick={save}
              >
                <Save className="size-3.5" />
                <span>{status === "saving" ? "Saving…" : "Save"}</span>
              </Button>
            </div>
          </div>
          {text === null ? (
            <div className="flex-1" />
          ) : (
            <Code
              key={version}
              value={text}
              language="toml"
              known={() => known.current}
              onSave={save}
              onChange={(value) => {
                setText(value);
                latest.current = value;
                dirty.current = value !== savedText;
                if (status === "saved") setStatus("");
              }}
            />
          )}
          <div className="flex min-h-9 shrink-0 flex-wrap items-center gap-x-4 border-t border-divider bg-default-50/60 px-4 text-[11px] text-default-400 dark:bg-default-50/40">
            <span className="inline-flex items-center gap-1.5">
              <kbd className="kbd-key">⌃ Space</kbd>
              <span>suggest</span>
            </span>
            <span className="inline-flex items-center gap-1.5">
              <kbd className="kbd-key">⌘S</kbd>
              <span>save</span>
            </span>
          </div>
        </Card>
      ) : (
        <div className="space-y-8">
          <section>
            <Label text="Agent behavior" />
            <div className="settings-list">
              <div className="flex flex-wrap items-center justify-between gap-4 max-lg:flex-col max-lg:items-start">
                <div className="min-w-0 flex-1">
                  <div className="text-[14px] font-medium">When agents use gw</div>
                  <p className="mt-0.5 text-[13px] text-default-500">
                    {useWhen === "relevant" ? (
                      "Auto-triggered whenever a request needs one of your apps. Agents see your app list up front."
                    ) : (
                      <>
                        Explicit only: agents use gw when you mention it, e.g.{" "}
                        <span className="font-mono">"gw: what's on my list?"</span>
                      </>
                    )}
                  </p>
                </div>
                <div role="radiogroup" aria-label="When agents use gw" className="choice">
                  {(
                    [
                      ["asked", "when I say gw"],
                      ["relevant", "whenever it fits"],
                    ] as const
                  ).map(([value, label]) => {
                    const on = useWhen === value;
                    return (
                      <button
                        key={value}
                        role="radio"
                        aria-checked={on}
                        onClick={() => !on && updateSettings({ use_when: value })}
                      >
                        {label}
                      </button>
                    );
                  })}
                </div>
              </div>

              <div className="flex flex-wrap items-center justify-between gap-4 max-lg:flex-col max-lg:items-start">
                <div className="min-w-0 flex-1">
                  <div className="text-[14px] font-medium">Write tools</div>
                  <p className={cn("mt-0.5 text-[13px] text-default-500", confirmMode === "off" && "text-danger-ink")}>
                    {confirmMode === "deny" &&
                      "Read-only: agents only see tools that read. Tools that send, change, or delete are hidden, as if they didn't exist."}
                    {confirmMode === "dialog" && "Ask me on screen before anything is sent, changed, or deleted."}
                    {confirmMode === "off" &&
                      "Auto-accept: write tools run without asking. Agents can send, change, and delete on their own."}{" "}
                    A tool's own setting (in its app) wins over this.
                  </p>
                </div>
                <div role="radiogroup" aria-label="Write tools" className="choice">
                  {(
                    [
                      ["deny", "read-only"],
                      ["dialog", "ask me"],
                      ["off", "auto-accept"],
                    ] as const
                  ).map(([value, label]) => {
                    const on = confirmMode === value;
                    const danger = value === "off";
                    return (
                      <button
                        key={value}
                        role="radio"
                        aria-checked={on}
                        title={danger ? "Dangerous: write tools run without asking" : undefined}
                        onClick={() => {
                          if (on) return;
                          if (danger) setConfirmingAuto(true);
                          else updateSettings({ confirm: value });
                        }}
                        className={danger ? (on ? "bg-danger/15 text-danger-ink" : "text-warning-ink") : undefined}
                      >
                        {danger && <AlertTriangle className="size-3" aria-hidden />}
                        {label}
                      </button>
                    );
                  })}
                </div>
              </div>
            </div>
          </section>

          <section>
            <Label text="Service & limits" />
            <div className="settings-list">
              {(
                [
                  [
                    "remote_idle_minutes",
                    "Remote idle timeout",
                    "Close idle connections to remote MCP servers after this many minutes.",
                    "minutes",
                  ],
                  [
                    "max_response_chars",
                    "Max response size",
                    "Truncate tool outputs longer than this many characters.",
                    "characters",
                  ],
                ] as const
              ).map(([field, label, description, unit]) => (
                <div key={field} className="flex items-center justify-between gap-4">
                  <div className="min-w-0 flex-1">
                    <div className="text-[14px] font-medium">{label}</div>
                    <p className="mt-0.5 text-[13px] text-default-500">{description}</p>
                  </div>
                  <div className="flex items-center gap-3">
                    <Input
                      className="w-24 text-right"
                      key={settings?.[field]}
                      disabled={!settings}
                      type="number"
                      min="0"
                      aria-label={`${label} in ${unit}`}
                      defaultValue={settings?.[field]}
                      onKeyDown={(e) => e.key === "Enter" && e.currentTarget.blur()}
                      onBlur={(e) => {
                        const el = e.currentTarget;
                        if (el.value && el.validity.valid && el.valueAsNumber !== settings?.[field])
                          updateSettings({ [field]: el.valueAsNumber });
                        else el.value = String(settings?.[field] ?? "");
                      }}
                    />
                    <span className="unit">{unit}</span>
                  </div>
                </div>
              ))}

              <div className="flex items-center justify-between gap-4">
                <div className="min-w-0 flex-1">
                  <div className="text-[14px] font-medium">App idle timeout</div>
                  <p className="mt-0.5 text-[13px] text-default-500">
                    Stop an app server after this many minutes without a call.
                  </p>
                </div>
                <div className="flex items-center gap-3">
                  <Input
                    type="number"
                    min={0}
                    value={idleInput}
                    onChange={(e) => setIdleInput(e.target.value)}
                    onBlur={() => commitNumber("idle_minutes", idleInput)}
                    onKeyDown={(e) => e.key === "Enter" && commitNumber("idle_minutes", idleInput)}
                    className="w-24 text-right"
                    aria-label="App idle timeout in minutes"
                  />
                  <span className="unit">minutes</span>
                </div>
              </div>

              <div className="flex items-center justify-between gap-4">
                <div className="min-w-0 flex-1">
                  <div className="text-[14px] font-medium">Service exit timeout</div>
                  <p className="mt-0.5 text-[13px] text-default-500">
                    Stop the background gw service after this many minutes with no clients.
                  </p>
                </div>
                <div className="flex items-center gap-3">
                  <Input
                    type="number"
                    min={0}
                    value={exitInput}
                    onChange={(e) => setExitInput(e.target.value)}
                    onBlur={() => commitNumber("exit_minutes", exitInput)}
                    onKeyDown={(e) => e.key === "Enter" && commitNumber("exit_minutes", exitInput)}
                    className="w-24 text-right"
                    aria-label="Service exit timeout in minutes"
                  />
                  <span className="unit">minutes</span>
                </div>
              </div>

              <div>
                <div className="text-[14px] font-medium">Extra PATH folders</div>
                <p className="mt-0.5 text-[13px] text-default-500">
                  Folders searched first when launching local MCP server commands.
                </p>
                {paths.length > 0 && (
                  <div className="mt-2.5 flex flex-wrap gap-1.5">
                    {paths.map((dir) => (
                      <span
                        key={dir}
                        className="inline-flex max-w-full break-all items-center gap-1.5 rounded-full bg-default-100 px-3 py-1 font-mono text-[11.5px] text-foreground"
                      >
                        {dir}
                        <button
                          type="button"
                          onClick={() => removePath(dir)}
                          className="text-default-400 hover:text-foreground"
                          aria-label={`Remove ${dir}`}
                        >
                          <X className="size-3" />
                        </button>
                      </span>
                    ))}
                  </div>
                )}
                <div className="mt-3 flex gap-2">
                  <Input
                    value={newPath}
                    onChange={(e) => setNewPath(e.target.value)}
                    onKeyDown={(e) => e.key === "Enter" && addPath()}
                    placeholder="/opt/homebrew/bin"
                    className="font-mono text-[12px]"
                  />
                  <Button
                    type="button"
                    variant="solid"
                    size="sm"
                    onClick={addPath}
                    disabled={!newPath.trim()}
                    className="h-9 shrink-0 px-3.5"
                  >
                    <Plus className="size-3.5" />
                    Add
                  </Button>
                </div>
              </div>
            </div>
          </section>

          {state && state.apps.length > 0 && (
            <section>
              <Label text="Connected apps" count={state.apps.length} />
              <div className="settings-list">
                {state.apps.map((app) => (
                  <div key={app.id} className="flex items-center gap-3">
                    <Dot tone={dotOf(app)} />
                    <div className="min-w-0 flex-1">
                      <div className="flex items-center gap-2">
                        <span className="truncate text-[14px] font-medium">{app.title ?? app.id}</span>
                        {app.alias && (
                          <span className="rounded-full bg-default-100 px-2 py-0.5 font-mono text-[10.5px] text-default-500">
                            {app.alias}
                          </span>
                        )}
                      </div>
                      {app.about && <div className="truncate text-[13px] text-default-500">{app.about}</div>}
                    </div>
                    <Switch label={"Enable " + app.id} on={app.enabled} onChange={(enabled) => toggleApp(app.id, enabled)} />
                    <Button
                      variant="light"
                      size="sm"
                      onClick={() => go(`apps/${app.id}`)}
                      className="px-2.5 text-default-500 hover:text-foreground"
                    >
                      Rules
                      <ChevronRight className="size-3.5" />
                    </Button>
                  </div>
                ))}
              </div>
            </section>
          )}
        </div>
      )}

      <AutoAcceptDialog
        open={confirmingAuto}
        onClose={() => setConfirmingAuto(false)}
        onConfirm={() => {
          setConfirmingAuto(false);
          updateSettings({ confirm: "off" });
        }}
      />
    </div>
  );
}

/** Auto-accept only after the person says they understand what it does. */
function AutoAcceptDialog({
  open,
  onClose,
  onConfirm,
}: {
  open: boolean;
  onClose: () => void;
  onConfirm: () => void;
}) {
  const [understood, setUnderstood] = useState(false);
  useEffect(() => {
    if (!open) setUnderstood(false);
  }, [open]);
  return (
    <Dialog open={open} onClose={onClose} title="Turn on auto-accept?">
      <div className="p-6">
        <div className="flex items-center gap-2.5 pr-7">
          <span className="grid size-8 place-items-center rounded-xl bg-danger/15 text-danger-ink">
            <AlertTriangle className="size-4" />
          </span>
          <h2 className="text-[15.5px] font-semibold">Turn on auto-accept?</h2>
        </div>
        <div className="mt-4 space-y-2 text-[13px] text-foreground/85">
          <p>
            Every write tool will run <span className="font-medium text-foreground">without asking you</span>.
            Agents can send emails, edit or delete documents, post messages, and change data in your apps on their
            own.
          </p>
          <p>
            A misled or mistaken agent can do real damage that can't be undone. Tools you set to{" "}
            <span className="font-mono">asks</span> or <span className="font-mono">off</span> in an app keep that
            setting.
          </p>
          <p className="text-default-500">
            Each app needs your approval again once before it runs with auto-accept on.
          </p>
        </div>
        <label className="mt-5 flex cursor-pointer items-start gap-2.5 rounded-2xl bg-danger/10 px-3.5 py-3 text-[12.5px]">
          <input
            type="checkbox"
            checked={understood}
            onChange={(e) => setUnderstood(e.target.checked)}
            className="mt-0.5 size-3.5 accent-danger"
          />
          <span>I understand that agents will be able to send, change and delete things without asking me.</span>
        </label>
        <div className="mt-5 flex flex-wrap justify-end gap-2">
          <Button variant="light" size="md" onClick={onClose}>
            Cancel
          </Button>
          <Button variant="danger-flat" size="md" disabled={!understood} onClick={onConfirm}>
            <AlertTriangle className="size-3.5" />
            Turn on auto-accept
          </Button>
        </div>
      </div>
    </Dialog>
  );
}
