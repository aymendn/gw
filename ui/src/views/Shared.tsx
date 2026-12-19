import { useState } from "react";
import { post, type AppRow, type CatalogApp } from "@/api";
import { useRun } from "@/run";
import { Button } from "@/components/ui/button";
import { Badge } from "@/components/ui/badge";

export function Status({ rows }: { rows: AppRow[] }) {
  return rows.some((a) => a.problem || a.auth_warning) ? (
    <Badge tone="warning">Needs sign-in</Badge>
  ) : rows.some((a) => a.enabled) ? (
    <Badge tone="success">Ready</Badge>
  ) : (
    <Badge>Paused</Badge>
  );
}
export function Reconnect({ app, long = false }: { app: AppRow; long?: boolean }) {
  const run = useRun();
  const [busy, set] = useState(false);
  async function connect() {
    set(true);
    try {
      if (app.auth_kind !== "oauth") return await run(["auth", app.id]);
      const tab = window.open("about:blank", "_blank");
      if (tab) tab.opener = null;
      try {
        const { url } = await post<{ url: string }>("/connect-link", { id: app.id });
        if (tab) tab.location.replace(url);
        else location.assign(url);
      } catch {
        tab?.close();
        await run(["auth", app.id]);
      }
    } finally {
      set(false);
    }
  }
  return (
    <Button variant="bordered" disabled={busy} onClick={connect}>
      Reconnect{long && app.auth_kind === "oauth" ? " in browser" : ""}
    </Button>
  );
}
export function Categories({ value, onChange }: { value: string; onChange: (s: string) => void }) {
  return (
    <div className="filters">
      {["All", "Google", "Tasks", "Notes", "Design", "Dev", "Data", "Other"].map((c) => (
        <button key={c} aria-pressed={value === c} onClick={() => onChange(c)}>
          {c}
        </button>
      ))}
    </div>
  );
}
export function Snippet({ text }: { text: string }) {
  const [label, set] = useState("Copy");
  return (
    <div className="line rounded-2xl border border-divider bg-default-100/75 p-3.5 dark:bg-content1">
      <pre className="min-w-0 flex-1 overflow-auto font-mono text-xs leading-relaxed">{text}</pre>
      <Button
        variant="bordered"
        size="sm"
        onClick={async () => {
          try {
            await navigator.clipboard.writeText(text);
            set("Copied");
          } catch {
            set("Copy failed");
          }
          setTimeout(() => set("Copy"), 2000);
        }}
      >
        {label}
      </Button>
    </div>
  );
}

export function SetupSteps({ setup }: { setup: CatalogApp }) {
  return (
    <>
      {setup.community && (
        <div className="space-y-2 rounded-xl bg-warning/10 p-3 text-sm">
          <Badge tone="warning">Community</Badge>
          <p>
            Maintained by{" "}
            <a className="break-words underline" href={`https://github.com/${setup.community}`} target="_blank" rel="noreferrer">
              {setup.community}
            </a>
            . This third-party server runs locally and can access the credentials or files you provide.
          </p>
        </div>
      )}
      <ol className="list-decimal space-y-3 pl-5 text-sm leading-6">
        {setup.setup.map((step) => (
          <li className="break-words" key={step}>
            {step.split(/(https:\/\/[^\s]+)/).map((part, i) =>
              part.startsWith("https://") ? (
                <a key={i} href={part} target="_blank" rel="noreferrer" className="underline">{part}</a>
              ) : part,
            )}
          </li>
        ))}
      </ol>
    </>
  );
}
