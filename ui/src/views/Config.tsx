import { useEffect, useRef, useState } from "react";
import { api, patch, put, refreshAll, setCached, useApi, type State, type UseWhen } from "@/api";
import { cn } from "@/lib/utils";
import { Card } from "@/components/ui/section";
import { Code } from "@/components/code";

export default function Config() {
  const { data } = useApi<{ text: string }>("/config");
  const { data: state } = useApi<State>("/state");
  const { data: keys } = useApi<string[]>("/keys");
  const [text, setText] = useState<string | null>(data?.text ?? null);
  const [status, setStatus] = useState("");
  // Bumped when the file changes from outside the editor, to show the new text.
  const [version, setVersion] = useState(0);
  const timer = useRef(0);
  const latest = useRef("");
  const known = useRef({ servers: [] as string[], keys: [] as string[] });
  known.current = { servers: state?.apps.map((a) => a.id) ?? [], keys: keys ?? [] };

  useEffect(() => {
    if (text === null && data) setText(data.text);
  }, [data, text]);
  useEffect(() => () => clearTimeout(timer.current), []);

  const save = async () => {
    clearTimeout(timer.current);
    const value = latest.current;
    try {
      await put("/config", { text: value });
      setCached("/config", { text: value });
      setStatus("saved");
      refreshAll();
    } catch (e) {
      // Half-typed is fine: it's saved once it's valid again.
      const raw = (e as Error).message;
      const m = raw.match(/line (\d+), column \d+[\s\S]*\^\s*([^|]+?)\s*$/);
      setStatus(`not saved yet · ${m ? `line ${m[1]}: ${m[2]}` : raw}`);
    }
  };

  const setUseWhen = async (use_when: UseWhen) => {
    if (state) setCached("/state", { ...state, use_when });
    try {
      await patch("/settings", { use_when });
      const fresh = await api<{ text: string }>("/config");
      setCached("/config", fresh);
      setText(fresh.text);
      latest.current = fresh.text;
      setVersion((v) => v + 1);
      setStatus("saved");
      refreshAll();
    } catch (e) {
      setStatus((e as Error).message);
    }
  };

  return (
    <div className="space-y-3">
    <Card className="flex items-center gap-4 px-4 py-3">
      <div className="min-w-0 flex-1">
        <div className="text-[12.5px] font-medium">When agents use gw</div>
        <p className="mt-0.5 text-[12px] text-default-500">
          {state?.use_when === "relevant"
            ? "Whenever a request needs one of your apps. They see which apps you have, not their tools."
            : <>Only when your message says gw, as in <span className="font-mono">"gw: what's on my list?"</span></>}
        </p>
      </div>
      <div role="radiogroup" aria-label="When agents use gw" className="flex shrink-0 rounded-full bg-default-100 p-0.5 dark:bg-default-200/50">
        {([["asked", "when I say gw"], ["relevant", "whenever it fits"]] as const).map(([value, label]) => {
          const on = (state?.use_when ?? "asked") === value;
          return (
            <button
              key={value}
              role="radio"
              aria-checked={on}
              onClick={() => !on && setUseWhen(value)}
              className={cn("h-6 rounded-full px-3 font-mono text-[11.5px] transition-colors duration-150", on ? "bg-background text-foreground shadow-sm" : "text-default-500 hover:text-foreground")}
            >
              {label}
            </button>
          );
        })}
      </div>
    </Card>
    <Card className="flex h-[calc(100dvh-212px)] min-h-80 flex-col">
      <div className="flex h-10 shrink-0 items-center gap-2 border-b border-divider px-4 font-mono text-[11.5px]">
        <span className="text-default-500">~/.gw/</span>config.toml
        <span className={cn("ml-auto truncate text-default-400", status && status !== "saved" && "text-warning-ink")} title={status}>{status}</span>
      </div>
      {text === null ? <div className="flex-1" /> : (
        <Code
          key={version}
          value={text}
          language="toml"
          known={() => known.current}
          onSave={save}
          onChange={(value) => {
            latest.current = value;
            setStatus("");
            clearTimeout(timer.current);
            timer.current = window.setTimeout(save, 700);
          }}
        />
      )}
      <div className="flex h-8 shrink-0 items-center gap-4 border-t border-divider px-4 font-mono text-[10.5px] text-default-400">
        <span><kbd>ctrl space</kbd> suggest</span>
        <span><kbd>⌘S</kbd> save now</span>
        <span>saves by itself once it's valid</span>
      </div>
    </Card>
    </div>
  );
}
