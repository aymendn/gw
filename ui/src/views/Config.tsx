import { useEffect, useRef, useState } from "react";
import { put, refreshAll, setCached, useApi, type State } from "@/api";
import { cn } from "@/lib/utils";
import { Card } from "@/components/ui/section";
import { Code } from "@/components/code";

export default function Config() {
  const { data } = useApi<{ text: string }>("/config");
  const { data: state } = useApi<State>("/state");
  const { data: keys } = useApi<string[]>("/keys");
  const [text, setText] = useState<string | null>(data?.text ?? null);
  const [status, setStatus] = useState("");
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

  return (
    <Card className="flex h-[calc(100dvh-140px)] min-h-80 flex-col">
      <div className="flex h-10 shrink-0 items-center gap-2 border-b border-divider px-4 font-mono text-[11.5px]">
        <span className="text-default-500">~/.gw/</span>config.toml
        <span className={cn("ml-auto truncate text-default-400", status && status !== "saved" && "text-warning-ink")} title={status}>{status}</span>
      </div>
      {text === null ? <div className="flex-1" /> : (
        <Code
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
  );
}
