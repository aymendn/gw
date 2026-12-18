import { useEffect, useRef, useState } from "react";
import { AlertTriangle, ChevronRight, Code2, Plus, SlidersHorizontal, X } from "lucide-react";
import {
  api,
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
import { Switch } from "@/components/ui/switch";
import { Code } from "@/components/code";
import { Dialog } from "@/components/ui/dialog";
import { dotOf } from "@/api";

import Keys from "./Keys";
import { KeyRound } from "lucide-react";
type Tab = "keys" | "code" | "configuration";

export default function Config({ secrets }: { secrets: boolean }) {
  const route = useRoute();
  const tab: Tab = secrets || route[1] === "keys" ? "keys" : route[1] === "code" ? "code" : "configuration";
  const { data } = useApi<{ text: string }>("/config");
  const { data: settings } = useApi<Settings>("/settings");
  const { data: state } = useApi<State>("/state");
  const { data: keys } = useApi<string[]>("/keys");
  const [text, setText] = useState<string | null>(data?.text ?? null);
  const [status, setStatus] = useState("");
  // Bumped when the file changes from outside the editor, to show the new text.
  const [version, setVersion] = useState(0);
  const [newPath, setNewPath] = useState("");
  const [idleInput, setIdleInput] = useState("");
  const [exitInput, setExitInput] = useState("");
  const [confirmingAuto, setConfirmingAuto] = useState(false);
  const timer = useRef(0);
  const dirty = useRef(false);
  const latest = useRef("");
  const known = useRef({ servers: [] as string[], keys: [] as string[] });
  known.current = { servers: state?.apps.map((a) => a.id) ?? [], keys: keys ?? [] };

  useEffect(() => {
    if (text === null && data) {
      setText(data.text);
      latest.current = data.text;
    }
  }, [data, text]);

  useEffect(() => {
    if (settings) {
      setIdleInput(String(settings.idle_minutes));
      setExitInput(String(settings.exit_minutes));
    }
  }, [settings?.idle_minutes, settings?.exit_minutes]);

  useEffect(() => () => clearTimeout(timer.current), []);

  const syncFromDisk = async () => {
    const [freshConfig, freshSettings] = await Promise.all([
      api<{ text: string }>("/config"),
      api<Settings>("/settings"),
    ]);
    setCached("/config", freshConfig);
    setCached("/settings", freshSettings);
    setText(freshConfig.text);
    latest.current = freshConfig.text;
    dirty.current = false;
    setVersion((v) => v + 1);
    refreshAll();
  };

  const save = async () => {
    clearTimeout(timer.current);
    const value = latest.current;
    try {
      await put("/config", { text: value });
      dirty.current = false;
      setCached("/config", { text: value });
      setStatus("saved");
      await refreshAll();
    } catch (e) {
      // Half-typed is fine: it's saved once it's valid again.
      const raw = (e as Error).message;
      const m = raw.match(/line (\d+), column \d+[\s\S]*\^\s*([^|]+?)\s*$/);
      setStatus(`not saved yet · ${m ? `line ${m[1]}: ${m[2]}` : raw}`);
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

  return (
    <div className="space-y-3">
      <div className="flex items-center gap-3">
        <div
          role="tablist"
          aria-label="Config view"
          className="inline-flex shrink-0 gap-0.5 rounded-xl bg-default-100 p-[3px]"
        >
          {(
            [
              ["configuration", "Configuration", SlidersHorizontal],
              ["code", "Code", Code2],
              ["keys", "Secrets", KeyRound],
            ] as const
          ).map(([id, label, Icon]) => {
            const active = tab === id;
            return (
              <button
                key={id}
                role="tab"
                aria-selected={active}
                onClick={() => switchTab(id)}
                className={cn(
                  "flex h-7 items-center gap-1.5 rounded-[9px] px-2 sm:px-3 text-[12px] font-medium transition-colors",
                  active
                    ? "bg-content1 text-foreground shadow-card dark:bg-default-300/70"
                    : "text-default-500 hover:text-foreground",
                )}
              >
                <Icon className="size-3.5" />
                {label}
              </button>
            );
          })}
        </div>
        <span
          className={cn(
            "ml-auto truncate font-mono text-[11.5px] text-default-400",
            status && status !== "saved" && "text-warning-ink",
          )}
          title={status}
        >
          {status}
        </span>
      </div>

      {tab === "keys" ? (
        <Keys />
      ) : tab === "code" ? (
        <Card className="flex h-[calc(100dvh-160px)] min-h-80 flex-col">
          <div className="flex h-10 shrink-0 items-center gap-2 border-b border-divider px-4 font-mono text-[11.5px]">
            <span className="text-default-500">~/.gw/</span>config.toml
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
                latest.current = value;
                dirty.current = true;
                setStatus("");
                clearTimeout(timer.current);
                timer.current = window.setTimeout(save, 700);
              }}
            />
          )}
          <div className="flex h-8 shrink-0 items-center gap-4 border-t border-divider px-4 font-mono text-[10.5px] text-default-400">
            <span>
              <kbd>ctrl space</kbd> suggest
            </span>
            <span>
              <kbd>⌘S</kbd> save now
            </span>
            <span>saves by itself once it's valid</span>
          </div>
        </Card>
      ) : (
        <div className="space-y-4">
          <section>
            <Label text="agent behavior" />
            <Card className="divide-y divide-divider">
              <div className="flex flex-wrap items-center justify-between gap-4 px-4 py-3.5">
                <div className="min-w-0 flex-1">
                  <div className="text-[13px] font-medium">When agents use gw</div>
                  <p className="mt-0.5 text-[12px] text-default-500">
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
                <div
                  role="radiogroup"
                  aria-label="When agents use gw"
                  className="flex shrink-0 rounded-full bg-default-100 p-0.5 dark:bg-default-200/50"
                >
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
                        className={cn(
                          "h-7 rounded-full px-3 font-mono text-[11.5px] transition-colors duration-150",
                          on
                            ? "bg-background text-foreground shadow-sm"
                            : "text-default-500 hover:text-foreground",
                        )}
                      >
                        {label}
                      </button>
                    );
                  })}
                </div>
              </div>

              <div className="flex flex-wrap items-center justify-between gap-4 px-4 py-3.5">
                <div className="min-w-0 flex-1">
                  <div className="text-[13px] font-medium">Write tools</div>
                  <p
                    className={cn(
                      "mt-0.5 text-[12px] text-default-500",
                      confirmMode === "off" && "text-danger-ink",
                    )}
                  >
                    {confirmMode === "deny" &&
                      "Read-only: agents only see tools that read. Tools that send, change, or delete are hidden, as if they didn't exist."}
                    {confirmMode === "dialog" && "Ask me on screen before anything is sent, changed, or deleted."}
                    {confirmMode === "off" &&
                      "Auto-accept: write tools run without asking. Agents can send, change, and delete on their own."}{" "}
                    A tool's own setting (in its app) wins over this.
                  </p>
                </div>
                <div
                  role="radiogroup"
                  aria-label="Write tools"
                  className="flex shrink-0 rounded-full bg-default-100 p-0.5 dark:bg-default-200/50"
                >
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
                        className={cn(
                          "inline-flex h-7 items-center gap-1 rounded-full px-3 font-mono text-[11.5px] transition-colors duration-150",
                          on
                            ? danger
                              ? "bg-danger/15 text-danger-ink shadow-sm"
                              : "bg-background text-foreground shadow-sm"
                            : danger
                              ? "text-warning-ink hover:text-danger-ink"
                              : "text-default-500 hover:text-foreground",
                        )}
                      >
                        {danger && <AlertTriangle className="size-3" aria-hidden />}
                        {label}
                      </button>
                    );
                  })}
                </div>
              </div>
            </Card>
          </section>

          <section>
            <Label text="Service & limits" />
            <Card className="mb-3 divide-y divide-divider">
              {(
                [
                  ["remote_idle_minutes", "Remote idle timeout", "minutes"],
                  ["max_response_chars", "Max response size", "characters"],
                ] as const
              ).map(([field, label, unit]) => (
                <label key={field} className="flex items-center gap-3 p-4">
                  <span className="flex-1 font-medium">{label}</span>
                  <Input
                    className="w-28"
                    key={settings?.[field]}
                    disabled={!settings}
                    type="number"
                    min="0"
                    defaultValue={settings?.[field]}
                    onBlur={(e) => {
                      const el = e.currentTarget;
                      if (el.value && el.validity.valid && el.valueAsNumber !== settings?.[field])
                        updateSettings({ [field]: el.valueAsNumber });
                      else el.value = String(settings?.[field]);
                    }}
                  />
                  {unit}
                </label>
              ))}
            </Card>
            <Card className="divide-y divide-divider">
              <div className="flex items-center justify-between gap-4 px-4 py-3.5">
                <div className="min-w-0 flex-1">
                  <div className="text-[13px] font-medium">App idle timeout</div>
                  <p className="mt-0.5 text-[12px] text-default-500">
                    Stop an app server after this many minutes without a call.
                  </p>
                </div>
                <div className="flex items-center gap-2">
                  <Input
                    type="number"
                    min={0}
                    value={idleInput}
                    onChange={(e) => setIdleInput(e.target.value)}
                    onBlur={() => commitNumber("idle_minutes", idleInput)}
                    onKeyDown={(e) => e.key === "Enter" && commitNumber("idle_minutes", idleInput)}
                    className="w-20 text-right font-mono"
                    aria-label="App idle timeout in minutes"
                  />
                  <span className="font-mono text-[11.5px] text-default-400">min</span>
                </div>
              </div>

              <div className="flex items-center justify-between gap-4 px-4 py-3.5">
                <div className="min-w-0 flex-1">
                  <div className="text-[13px] font-medium">Service exit timeout</div>
                  <p className="mt-0.5 text-[12px] text-default-500">
                    Stop the background gw service after this many minutes with no clients.
                  </p>
                </div>
                <div className="flex items-center gap-2">
                  <Input
                    type="number"
                    min={0}
                    value={exitInput}
                    onChange={(e) => setExitInput(e.target.value)}
                    onBlur={() => commitNumber("exit_minutes", exitInput)}
                    onKeyDown={(e) => e.key === "Enter" && commitNumber("exit_minutes", exitInput)}
                    className="w-20 text-right font-mono"
                    aria-label="Service exit timeout in minutes"
                  />
                  <span className="font-mono text-[11.5px] text-default-400">min</span>
                </div>
              </div>

              <div className="px-4 py-3.5">
                <div className="text-[13px] font-medium">Extra PATH folders</div>
                <p className="mt-0.5 text-[12px] text-default-500">
                  Folders searched first when launching local MCP server commands.
                </p>
                {paths.length > 0 && (
                  <div className="mt-2.5 flex flex-wrap gap-1.5">
                    {paths.map((dir) => (
                      <span
                        key={dir}
                        className="inline-flex items-center gap-1.5 rounded-lg bg-default-100 px-2.5 py-1 font-mono text-[11.5px] text-foreground"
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
                <div className="mt-2.5 flex gap-2">
                  <Input
                    value={newPath}
                    onChange={(e) => setNewPath(e.target.value)}
                    onKeyDown={(e) => e.key === "Enter" && addPath()}
                    placeholder="/opt/homebrew/bin"
                    className="font-mono text-[12px]"
                  />
                  <Button
                    type="button"
                    variant="flat"
                    size="sm"
                    onClick={addPath}
                    disabled={!newPath.trim()}
                    className="h-9 shrink-0 rounded-xl px-3"
                  >
                    <Plus className="size-3.5" />
                    Add
                  </Button>
                </div>
              </div>
            </Card>
          </section>

          {state && state.apps.length > 0 && (
            <section>
              <Label text="connected apps" count={state.apps.length} />
              <Card className="divide-y divide-divider">
                {state.apps.map((app) => (
                  <div key={app.id} className="flex items-center gap-3 px-4 py-2.5">
                    <Dot tone={dotOf(app)} />
                    <div className="min-w-0 flex-1">
                      <div className="flex items-center gap-2">
                        <span className="truncate font-mono text-[12.5px] font-medium">{app.title ?? app.id}</span>
                        {app.alias && (
                          <span className="rounded-md bg-default-100 px-1.5 py-0.5 font-mono text-[10.5px] text-default-500">
                            {app.alias}
                          </span>
                        )}
                      </div>
                      {app.about && <div className="truncate text-[11.5px] text-default-500">{app.about}</div>}
                    </div>
                    <Switch on={app.enabled} onChange={(enabled) => toggleApp(app.id, enabled)} />
                    <Button
                      variant="light"
                      size="sm"
                      onClick={() => go(`apps/${app.id}`)}
                      className="rounded-lg px-2 text-default-500 hover:text-foreground"
                    >
                      Rules
                      <ChevronRight className="size-3.5" />
                    </Button>
                  </div>
                ))}
              </Card>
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
        <div className="flex items-center gap-2.5">
          <span className="grid size-8 place-items-center rounded-xl bg-danger/15 text-danger-ink">
            <AlertTriangle className="size-4" />
          </span>
          <h2 className="text-[15px] font-semibold">Turn on auto-accept?</h2>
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
        <label className="mt-5 flex cursor-pointer items-start gap-2.5 rounded-xl bg-danger/10 px-3 py-2.5 text-[12.5px]">
          <input
            type="checkbox"
            checked={understood}
            onChange={(e) => setUnderstood(e.target.checked)}
            className="mt-0.5 size-3.5 accent-danger"
          />
          <span>I understand that agents will be able to send, change and delete things without asking me.</span>
        </label>
        <div className="mt-5 flex justify-end gap-2">
          <Button variant="light" size="md" onClick={onClose}>
            Cancel
          </Button>
          <Button variant="danger-flat" size="md" disabled={!understood} onClick={onConfirm}>
            <AlertTriangle />
            Turn on auto-accept
          </Button>
        </div>
      </div>
    </Dialog>
  );
}
