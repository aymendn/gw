import { DropdownMenu as Menu } from "radix-ui";
import { useCallback, useEffect, useRef, useState } from "react";
import {
  ArrowLeft,
  ArrowUpRight,
  BookOpen,
  Check,
  Ellipsis,
  FileText,
  Plus,
  RotateCcw,
  Save,
  Trash2,
  X,
} from "lucide-react";
import { api, del, put, refreshAll, setCached, useApi, type Skills as SkillsData } from "@/api";
import { go, setNavigationGuard } from "@/router";
import { cn } from "@/lib/utils";
import AppIcon from "@/components/AppIcon";
import { Code } from "@/components/code";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { ConfirmDialog, Dialog } from "@/components/ui/dialog";
import { Empty, Skeleton } from "@/components/ui/section";

export type SkillPick = {
  name: string;
  shortName: string;
  kind: "notes" | "skill" | "offered";
  about?: string;
  appId?: string;
  appTitle?: string;
};

export function findSkill(data: SkillsData, name: string): SkillPick | null {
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

export function SkillEditorPanel({
  name,
  data,
  onClose,
  onBack,
  backLabel,
  onNewSkill,
  showOpenInSkills = false,
}: {
  name: string;
  data?: SkillsData;
  onClose: () => void;
  onBack?: () => void;
  backLabel?: string;
  onNewSkill?: (scope?: string) => void;
  showOpenInSkills?: boolean;
}) {
  if (!data) {
    return (
      <div className="flex h-full flex-col">
        <PanelChrome onClose={onClose} onBack={onBack} backLabel={backLabel} title="Loading…" />
        <div className="p-6">
          <Skeleton rows={4} />
        </div>
      </div>
    );
  }

  const pick = findSkill(data, name);
  if (!pick) {
    return (
      <div className="flex h-full flex-col">
        <PanelChrome onClose={onClose} onBack={onBack} backLabel={backLabel} title={name} />
        <div className="p-6">
          <Empty>
            <p>Skill “{name}” was not found.</p>
            <div className="mt-4">
              <Button variant="bordered" onClick={onBack ?? onClose}>
                {backLabel ?? "Close"}
              </Button>
            </div>
          </Empty>
        </div>
      </div>
    );
  }

  return (
    <SkillEditorLoaded
      key={pick.name}
      pick={pick}
      onClose={onClose}
      onBack={onBack}
      backLabel={backLabel}
      onNewSkill={onNewSkill}
      showOpenInSkills={showOpenInSkills}
    />
  );
}

function PanelChrome({
  title,
  onClose,
  onBack,
  backLabel,
}: {
  title: string;
  onClose: () => void;
  onBack?: () => void;
  backLabel?: string;
}) {
  return (
    <header className="flex shrink-0 items-center justify-between gap-2 border-b border-divider px-4 py-3 sm:px-5">
      <div className="flex min-w-0 items-center gap-2">
        {onBack && (
          <Button variant="light" size="sm" onClick={onBack} className="-ml-1.5 px-2.5">
            <ArrowLeft className="size-3.5" />
            <span>{backLabel ?? "Back"}</span>
          </Button>
        )}
        <span className="truncate font-semibold">{title}</span>
      </div>
      <Button variant="light" size="icon" onClick={onClose} aria-label="Close panel" title="Close (Esc)">
        <X className="size-4" />
      </Button>
    </header>
  );
}

function SkillEditorLoaded({
  pick,
  onClose,
  onBack,
  backLabel,
  onNewSkill,
  showOpenInSkills,
}: {
  pick: SkillPick;
  onClose: () => void;
  onBack?: () => void;
  backLabel?: string;
  onNewSkill?: (scope?: string) => void;
  showOpenInSkills: boolean;
}) {
  const path = pick.kind === "offered" ? null : `/skill?name=${encodeURIComponent(pick.name)}`;
  const { data: file } = useApi<{ text: string }>(path);
  const [text, setText] = useState<string | null>(file?.text ?? null);
  const [savedText, setSavedText] = useState<string | null>(file?.text ?? null);
  const [editorVersion, setEditorVersion] = useState(0);
  const [saveState, setSaveState] = useState<"idle" | "saving" | "saved" | "error">("idle");
  const [errorMsg, setErrorMsg] = useState("");
  const [confirmDelete, setConfirmDelete] = useState(false);
  const [pendingAction, setPendingAction] = useState<(() => void) | null>(null);
  const menuTrigger = useRef<HTMLButtonElement>(null);

  useEffect(() => {
    if (text === null && file) {
      setText(file.text);
      setSavedText(file.text);
    }
  }, [file, text]);

  const isDirty = pick.kind !== "offered" && text !== null && savedText !== null && text !== savedText;

  const save = useCallback(async (): Promise<boolean> => {
    if (pick.kind === "offered" || text === null || !path) return true;
    setSaveState("saving");
    setErrorMsg("");
    try {
      await put("/skill", { name: pick.name, text });
      setCached(path, { text });
      setSavedText(text);
      setSaveState("saved");
      api<SkillsData>("/skills")
        .then((fresh) => setCached("/skills", fresh))
        .catch(() => {});
      return true;
    } catch (e) {
      setSaveState("error");
      setErrorMsg((e as Error).message);
      return false;
    }
  }, [path, pick.kind, pick.name, text]);

  const revert = () => {
    if (savedText === null) return;
    setText(savedText);
    setEditorVersion((v) => v + 1);
    setSaveState("idle");
    setErrorMsg("");
  };

  const guardAction = useCallback(
    (action: () => void) => {
      if (!isDirty) {
        action();
        return;
      }
      setPendingAction(() => action);
    },
    [isDirty],
  );

  // Intercept route navigation (e.g., clicking another skill or top tab) when there are unsaved changes.
  useEffect(() => {
    if (!isDirty) {
      setNavigationGuard(null);
      return;
    }
    setNavigationGuard((nextPath) => {
      setPendingAction(() => () => go(nextPath, false, true));
      return false;
    });
    return () => setNavigationGuard(null);
  }, [isDirty]);

  // Escape inside embedded skill editor (e.g. inside AppPanel) returns to parent first.
  useEffect(() => {
    if (!onBack) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== "Escape" || e.defaultPrevented) return;
      if (document.querySelector('[role="dialog"], [role="menu"], [role="listbox"]')) return;
      if ((e.target as HTMLElement).closest("input, textarea, select, [contenteditable], .cm-editor")) return;
      e.preventDefault();
      guardAction(onBack);
    };
    addEventListener("keydown", onKey, true);
    return () => removeEventListener("keydown", onKey, true);
  }, [onBack, guardAction]);

  const title = pick.kind === "notes" ? `${pick.appTitle} notes` : pick.shortName;
  const contextLine =
    pick.kind === "notes"
      ? `Usage notes · Read before using ${pick.appTitle}`
      : pick.appTitle
        ? `${pick.appTitle} skill${pick.about ? ` · ${pick.about}` : ""}`
        : pick.about || "General skill";

  const filePath = pick.kind === "notes" ? `${pick.name}.md` : pick.name;

  return (
    <div className="flex h-full min-h-0 flex-col">
      {/* Top sticky header bar */}
      <header className="shrink-0 border-b border-divider px-4 py-3 sm:px-5">
        {/* Sub-bar when opened from inside an App panel or on mobile */}
        <div className="mb-2.5 flex items-center justify-between gap-2">
          <div className="flex items-center gap-1.5">
            {onBack ? (
              <Button variant="light" size="sm" onClick={() => guardAction(onBack)} className="-ml-2 px-2.5">
                <ArrowLeft className="size-3.5" />
                <span>{backLabel ?? "Back"}</span>
              </Button>
            ) : (
              <Button
                variant="light"
                size="sm"
                onClick={() => guardAction(onClose)}
                className="-ml-2 px-2.5 lg:hidden"
              >
                <ArrowLeft className="size-3.5" />
                <span>Skills</span>
              </Button>
            )}
            {!onBack && (
              <span className="hidden items-center gap-1.5 text-xs text-default-400 lg:inline-flex">
                {pick.kind === "notes" ? <FileText className="size-3.5" /> : <BookOpen className="size-3.5" />}
                <span>{pick.appTitle ? `${pick.appTitle} · ${pick.kind === "notes" ? "Usage notes" : "Skill"}` : "General skill"}</span>
              </span>
            )}
          </div>

          <div className="flex items-center gap-1.5">
            {pick.kind !== "offered" && (
              <>
                <span
                  role="status"
                  className={cn(
                    "hidden items-center gap-1.5 text-xs sm:inline-flex",
                    saveState === "error"
                      ? "text-danger-ink"
                      : isDirty
                        ? "text-warning-ink"
                        : saveState === "saved"
                          ? "text-success-ink"
                          : "text-default-400",
                  )}
                >
                  {saveState === "saving" && "Saving…"}
                  {saveState === "error" && (errorMsg || "Save failed")}
                  {saveState !== "saving" && saveState !== "error" && isDirty && (
                    <>
                      <span className="size-1.5 rounded-full bg-warning" />
                      Unsaved
                    </>
                  )}
                  {saveState === "saved" && !isDirty && (
                    <>
                      <Check className="size-3.5" />
                      Saved
                    </>
                  )}
                </span>
                <Button
                  variant={isDirty ? "solid" : "bordered"}
                  size="sm"
                  disabled={saveState === "saving" || text === null || !isDirty}
                  onClick={save}
                  title="Save (⌘S)"
                >
                  <Save className="size-3.5" />
                  <span>{saveState === "saving" ? "Saving…" : "Save"}</span>
                </Button>
              </>
            )}

            <Menu.Root>
              <Menu.Trigger asChild>
                <Button
                  ref={menuTrigger}
                  variant="light"
                  size="icon"
                  aria-label="Skill actions"
                  className="data-[state=open]:bg-default-100"
                >
                  <Ellipsis className="size-4" />
                </Button>
              </Menu.Trigger>
              <Menu.Portal>
                <Menu.Content align="end" sideOffset={6} collisionPadding={12} className="popup min-w-52">
                  {pick.appId && !showOpenInSkills && (
                    <Menu.Item
                      className="menu-item"
                      onSelect={() => guardAction(() => go(`apps/${pick.appId}`, false, true))}
                    >
                      <ArrowUpRight className="size-4 text-default-400" />
                      Open {pick.appTitle} in Apps
                    </Menu.Item>
                  )}
                  {showOpenInSkills && (
                    <Menu.Item
                      className="menu-item"
                      onSelect={() => guardAction(() => go(`skills/${pick.name}`, false, true))}
                    >
                      <ArrowUpRight className="size-4 text-default-400" />
                      Open in Skills library
                    </Menu.Item>
                  )}
                  {onNewSkill && (
                    <Menu.Item className="menu-item" onSelect={() => onNewSkill(pick.appId ?? "")}>
                      <Plus className="size-4 text-default-400" />
                      New skill
                    </Menu.Item>
                  )}
                  {isDirty && (
                    <Menu.Item className="menu-item" onSelect={revert}>
                      <RotateCcw className="size-4 text-default-400" />
                      Revert changes
                    </Menu.Item>
                  )}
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

            <Button
              variant="bordered"
              size="icon"
              onClick={() => guardAction(onClose)}
              aria-label="Close editor"
              title="Close (Esc)"
              className="text-default-500 hover:text-foreground"
            >
              <X className="size-4" />
            </Button>
          </div>
        </div>

        {/* Title row */}
        <div className="flex items-center gap-3">
          {pick.appId ? (
            <AppIcon name={pick.appId} />
          ) : (
            <span
              aria-hidden
              className="flex size-10 shrink-0 items-center justify-center rounded-xl bg-content1 text-default-500 shadow-raised dark:bg-default-100"
            >
              <BookOpen className="size-5" />
            </span>
          )}
          <div className="min-w-0 flex-1">
            <div className="flex items-center gap-2">
              <h2 className="truncate text-[17px] font-semibold tracking-tight">{title}</h2>
              {pick.kind === "offered" && <Badge>Built-in</Badge>}
            </div>
            <p className="muted truncate" title={contextLine}>
              {contextLine}
            </p>
          </div>
        </div>
      </header>

      {/* Body: Read-only card OR full-height Markdown CodeMirror editor */}
      {pick.kind === "offered" ? (
        <div className="flex-1 overflow-y-auto p-5 sm:p-6">
          <div className="space-y-4 rounded-2xl border border-divider bg-default-50 p-5 dark:bg-content1">
            <div className="flex flex-wrap items-center gap-2 font-mono text-[12px] text-default-500">
              <span>{pick.name}</span>
              <Badge>Read-only</Badge>
            </div>
            {pick.about && <p className="text-[14px] leading-relaxed">{pick.about}</p>}
            <p className="muted">
              This skill is provided directly by {pick.appTitle ?? "the app"} itself, so agents can load it
              automatically without downloading or editing a local file.
            </p>
          </div>
        </div>
      ) : (
        <div className="flex min-h-0 flex-1 flex-col">
          {/* File path sub-bar */}
          <div className="flex h-9 shrink-0 items-center justify-between gap-3 border-b border-divider bg-default-50/70 px-4 font-mono text-[11.5px] sm:px-5 dark:bg-default-50/50">
            <span className="min-w-0 truncate text-default-500">
              <span className="hidden sm:inline">~/.gw/skills/</span>
              <span className="text-foreground">{filePath}</span>
            </span>
            {text !== null && (
              <span className="shrink-0 text-[11px] text-default-400 tabular-nums">
                {text.split("\n").length} lines
              </span>
            )}
          </div>

          {/* CodeMirror Markdown editor */}
          <div className="flex min-h-0 flex-1 flex-col bg-background">
            {text === null ? (
              <div className="p-5">
                <Skeleton rows={4} />
              </div>
            ) : (
              <Code
                key={`${pick.name}-${editorVersion}`}
                value={text}
                language="markdown"
                onChange={(val) => {
                  setText(val);
                  if (saveState === "saved" || saveState === "error") setSaveState("idle");
                }}
                onSave={save}
                placeholder={
                  pick.kind === "notes"
                    ? `How do you like ${pick.appTitle} used? Write plain instructions here. Agents read this before using ${pick.appTitle}.`
                    : "Write markdown instructions for agents…"
                }
              />
            )}
          </div>

          {/* Footer hints */}
          <footer className="flex min-h-9 shrink-0 flex-wrap items-center gap-x-4 gap-y-1 border-t border-divider bg-default-50/60 px-4 text-[11px] text-default-400 sm:px-5 dark:bg-default-50/40">
            <span className="inline-flex items-center gap-1.5">
              <kbd className="kbd-key">⌘S</kbd>
              <span>save</span>
            </span>
            <span className="inline-flex items-center gap-1.5">
              <kbd className="kbd-key">Esc</kbd>
              <span>{onBack ? "back" : "close"}</span>
            </span>
            <span className="ml-auto hidden truncate sm:inline">
              {pick.kind === "notes"
                ? `Loaded automatically before using ${pick.appTitle}`
                : "Frontmatter description tells agents when to load this skill"}
            </span>
          </footer>
        </div>
      )}

      {/* Delete confirmation */}
      <ConfirmDialog
        open={confirmDelete}
        returnFocus={menuTrigger.current}
        onClose={() => setConfirmDelete(false)}
        title="Delete skill?"
        action="Delete skill"
        onConfirm={async () => {
          setNavigationGuard(null);
          await del(`/skill?name=${encodeURIComponent(pick.name)}`);
          await refreshAll();
          if (onBack) onBack();
          else go("skills", true, true);
        }}
      >
        This permanently removes <span className="font-mono text-foreground">{pick.name}</span> from your skill
        library.
      </ConfirmDialog>

      {/* Unsaved changes dialog */}
      <Dialog open={pendingAction !== null} onClose={() => setPendingAction(null)} title="Unsaved changes">
        <div className="p-6">
          <h2 className="pr-8">Save changes to {title}?</h2>
          <p className="muted mt-2">Your edits haven't been saved yet. Save before leaving or discard them?</p>
          <div className="mt-6 flex flex-wrap justify-end gap-2">
            <Button variant="light" size="md" onClick={() => setPendingAction(null)}>
              Cancel
            </Button>
            <Button
              variant="bordered"
              size="md"
              onClick={() => {
                const fn = pendingAction;
                setPendingAction(null);
                setNavigationGuard(null);
                setSavedText(text);
                fn?.();
              }}
            >
              Discard
            </Button>
            <Button
              variant="solid"
              size="md"
              onClick={async () => {
                const fn = pendingAction;
                const ok = await save();
                if (ok) {
                  setPendingAction(null);
                  setNavigationGuard(null);
                  fn?.();
                }
              }}
            >
              <Save className="size-3.5" />
              Save & continue
            </Button>
          </div>
        </div>
      </Dialog>
    </div>
  );
}
