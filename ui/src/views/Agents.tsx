import { useState } from "react";
import { Check, Minus } from "lucide-react";
import { post, refreshAll, useApi, type AgentsResponse, type DuplicateMcp } from "@/api";
import { useRun } from "@/run";
import AppIcon from "@/components/AppIcon";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Segmented } from "@/components/ui/segmented";
import { Skeleton } from "@/components/ui/section";
import { Snippet } from "./Shared";

export function ImportServer({ server, label }: { server: Omit<DuplicateMcp, "source">; label: string }) {
  const run = useRun();
  const [busy, set] = useState(false);
  const [error, fail] = useState("");
  return (
    <div className="line flex-wrap border-t border-divider py-3">
      <div className="min-w-0 flex-1">
        <strong className="font-medium">{server.name}</strong>
        <p className="muted truncate">{server.url || server.command}</p>
        {error && (
          <p role="alert" className="text-sm text-danger-ink">
            {error}
          </p>
        )}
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
  const [busy, set] = useState(false);
  const [message, notify] = useState("");
  const [formatMode, setFormatMode] = useState<"json" | "toml">("json");

  if (!data) return error ? <p role="alert" className="notice">{error.message}</p> : <Skeleton rows={5} />;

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
    <div className="space-y-6">
      {message && (
        <p role="status" className="rounded-2xl border border-divider bg-default-50 px-4 py-2.5 text-sm">
          {message}
        </p>
      )}
      {!!conflicts.length && (
        <div className="notice">
          <div className="min-w-0 flex-1 space-y-1">
            <h2 className="text-[14.5px]">Conflicting instructions</h2>
            <p className="text-[13px]">Older instructions in CLAUDE.md or AGENTS.md may override your gateway settings.</p>
            {conflicts.map((c, i) => (
              <p className="break-all font-mono text-[12px] opacity-85" key={i}>
                {c.file} · {c.summary}
              </p>
            ))}
          </div>
          <Button variant="solid" disabled={busy || !conflicts.some((c) => c.fixable)} onClick={() => update()}>
            Fix automatically
          </Button>
        </div>
      )}

      <div className="overflow-hidden rounded-2xl border border-divider bg-content1 divide-y divide-divider">
        {data.agents.map((a) => (
          <section className="flex items-center gap-3.5 px-4 py-4 sm:px-5" key={a.id}>
            <AppIcon name={a.id} />
            <div className="min-w-0 flex-1">
              <div className="flex items-center gap-2">
                <h2 className="truncate text-[14.5px] font-medium">{a.name}</h2>
                {a.connected && (
                  <Badge className="max-sm:hidden" tone="success">
                    Connected
                  </Badge>
                )}
              </div>
              <p className="muted truncate font-mono text-[12px]" title={a.config_path ?? undefined}>
                {a.config_path || "Not detected"}
              </p>
              <div className="mt-1.5 flex gap-3 text-xs text-default-500">
                {(
                  [
                    ["MCP", a.connected],
                    ["Skill", a.skill_installed],
                  ] as const
                ).map(([name, on]) => (
                  <span key={name} className="inline-flex items-center gap-1">
                    {on ? <Check className="size-3.5 text-success-ink" /> : <Minus className="size-3.5 text-default-400" />}
                    {name}
                  </span>
                ))}
              </div>
            </div>
            {a.installed || a.connected ? (
              <Button variant={a.connected ? "bordered" : "solid"} disabled={busy} onClick={() => update(a.id, a.connected)}>
                {a.connected ? "Disconnect" : "Connect"}
              </Button>
            ) : (
              <span className="muted text-xs">Not installed</span>
            )}
          </section>
        ))}
      </div>

      {!!duplicates.length && (
        <section className="panel space-y-2">
          <h2>Direct MCP connections</h2>
          <p className="muted pb-2">Bring these servers into gw to manage their tools and permissions together.</p>
          {duplicates.map((s, i) => (
            <div key={i}>
              <p className="muted font-mono text-[11.5px]">{s.source}</p>
              <ImportServer server={s} label="Move to gw" />
            </div>
          ))}
        </section>
      )}

      <section className="space-y-3 pt-2">
        <div className="line flex-wrap justify-between">
          <h2>Connect another client</h2>
          <Segmented
            id="agent-snippet-format"
            aria-label="Snippet format"
            size="sm"
            value={formatMode}
            onChange={setFormatMode}
            options={[
              { value: "json", label: "JSON" },
              { value: "toml", label: "TOML" },
            ]}
          />
        </div>
        <Snippet
          text={
            formatMode === "toml"
              ? "[mcp_servers.gw]\ncommand = " + JSON.stringify(command) + '\nargs = ["stdio"]'
              : JSON.stringify({ mcpServers: { gw: { command, args: ["stdio"] } } }, null, 2)
          }
        />
      </section>
    </div>
  );
}
