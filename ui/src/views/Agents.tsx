import { useState } from "react";
import { Check, Minus } from "lucide-react";
import { post, refreshAll, useApi, type AgentsResponse, type DuplicateMcp } from "@/api";
import { useRun } from "@/run";
import AppIcon from "@/components/AppIcon";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Skeleton } from "@/components/ui/section";
import { Snippet } from "./Shared";

export function ImportServer({ server, label }: { server: Omit<DuplicateMcp, "source">; label: string }) {
  const run = useRun();
  const [busy, set] = useState(false),
    [error, fail] = useState("");
  return (
    <div className="line flex-wrap border-t border-divider py-3">
      <div className="min-w-0 flex-1">
        <strong>{server.name}</strong>
        <p className="muted truncate">{server.url || server.command}</p>
        {error && <p role="alert">{error}</p>}
      </div>
      <Button
        disabled={busy}
        variant="bordered"
        onClick={async () => {
          set(true);
          fail("");
          try {
            const { name, url, command, args } = server;
            const { id } = await post<{ id: number }>("/agents/import", {
              name,
              url: url ?? undefined,
              command: command ?? undefined,
              args,
            });
            await run(["add", name], id);
          } catch (e) {
            fail(String(e));
          } finally {
            set(false);
          }
        }}
      >
        {label}
      </Button>
    </div>
  );
}
export default function Agents() {
  const { data, error } = useApi<AgentsResponse>("/agents");
  const [busy, set] = useState(false),
    [message, notify] = useState(""),
    [toml, format] = useState(false);
  if (!data) return error ? <p role="alert">{error.message}</p> : <Skeleton rows={5} />;
  const conflicts = data.agents.flatMap((a) => a.conflicts);
  const duplicates = data.agents.flatMap((a) => a.duplicate_mcps);
  async function update(name?: string, remove?: boolean) {
    set(true);
    notify("");
    try {
      if (name) await post("/agents/connect", { name, remove });
      else {
        const { fixed } = await post<{ fixed: string[] }>("/agents/fix-conflicts", {});
        notify("Updated " + fixed.length + " files.");
      }
      await refreshAll();
    } catch (e) {
      notify(String(e));
    } finally {
      set(false);
    }
  }
  const command = data.gw_command || "gw";
  return (
    <div className="space-y-5">
      {message && <p role="status">{message}</p>}
      {!!conflicts.length && (
        <div className="notice">
          <div className="min-w-0 flex-1">
            <h2>Conflicting instructions</h2>
            <p>Older instructions in CLAUDE.md or AGENTS.md may override your gateway settings.</p>
            {conflicts.map((c, i) => (
              <p className="break-all" key={i}>
                {c.file} · {c.summary}
              </p>
            ))}
          </div>
          <Button variant="solid" disabled={busy || !conflicts.some((c) => c.fixable)} onClick={() => update()}>
            Fix automatically
          </Button>
        </div>
      )}
      <div className="grid gap-4 sm:grid-cols-2 lg:grid-cols-3">
        {data.agents.map((a) => (
          <section className="panel flex flex-col gap-4" key={a.id}>
            <div className="line flex-wrap">
              <AppIcon name={a.id} />
              <h2 className="flex-1">{a.name}</h2>
              <Badge tone={a.connected ? "success" : "default"}>
                {a.connected ? "Connected" : a.installed ? "Not connected" : "Not installed"}
              </Badge>
            </div>
            <div className="line muted">
              {[
                ["MCP", a.connected],
                ["Skill", a.skill_installed],
              ].map(([name, on]) => (
                <span key={String(name)} className="line">
                  {on ? <Check className="size-4 text-success-ink" /> : <Minus className="size-4" />}
                  {name}
                </span>
              ))}
            </div>
            <p className="muted break-all">{a.config_path}</p>
            <Button
              className="mt-auto"
              size="md"
              variant={a.connected ? "bordered" : "solid"}
              disabled={busy || (!a.installed && !a.connected)}
              onClick={() => update(a.id, a.connected)}
            >
              {a.connected ? "Disconnect" : "Connect"}
            </Button>
          </section>
        ))}
      </div>
      {!!duplicates.length && (
        <section className="panel">
          <h2>Direct MCP connections</h2>
          <p className="muted mb-4">Bring these servers into gw to manage their tools and permissions together.</p>
          {duplicates.map((s, i) => (
            <div key={i}>
              <p className="muted">{s.source}</p>
              <ImportServer server={s} label="Move to gw" />
            </div>
          ))}
        </section>
      )}
      <section className="panel space-y-3">
        <div className="line justify-between">
          <h2>Connect another client</h2>
          <div className="segments">
            {["JSON", "TOML"].map((v, i) => (
              <button key={v} aria-pressed={toml === !!i} onClick={() => format(!!i)}>
                {v}
              </button>
            ))}
          </div>
        </div>
        <Snippet
          text={
            toml
              ? "[mcp_servers.gw]\ncommand = " + JSON.stringify(command) + '\nargs = ["stdio"]'
              : JSON.stringify({ mcpServers: { gw: { command, args: ["stdio"] } } }, null, 2)
          }
        />
      </section>
    </div>
  );
}
