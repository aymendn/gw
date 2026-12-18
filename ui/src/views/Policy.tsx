import { useState } from "react";
import { patch, refreshAll, type AgentOverride, type AppDetail, type AppRow, type ConfirmMode } from "@/api";
import { Input } from "@/components/ui/input";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Reconnect, Status } from "./Shared";
import { go } from "@/router";

const modes = { deny: "Read-only", dialog: "Ask me", off: "Auto-accept" };
const agents = ["claude-code", "codex", "cursor", "opencode", "antigravity"];
const rules = ["allow", "confirm", "deny"] as const;
export default function Policy({ app, detail }: { app: AppRow; detail: AppDetail }) {
  const [overrides, set] = useState(detail.agents ?? {}),
    [status, notify] = useState("");
  const expiry = app.auth_expires_at ?? detail.auth_expires_at;
  const minutes = expiry ? Math.ceil((expiry - Date.now() / 1000) / 60) : null;
  function change(name: string, delta: Partial<AgentOverride>) {
    const current = overrides[name] ?? { allow: [], confirm: [], deny: [] };
    set({ ...overrides, [name]: { ...current, ...delta } });
  }
  return (
    <div className="space-y-6">
      <section className="panel space-y-3">
        <div className="line flex-wrap">
          <h2 className="flex-1">Authentication</h2>
          <Status rows={[app]} />
          <Reconnect app={app} long />
        </div>
        <div className="line flex-wrap">
          <Badge>
            {{ oauth: "OAuth", local: "Local", key: "API key", none: "No credentials" }[app.auth_kind]}
          </Badge>
          {detail.has_refresh_token && <Badge tone="success">Refresh token</Badge>}
          {minutes !== null && (
            <span className="muted">{minutes <= 0 ? "Expired" : "Expires in " + minutes + " min"}</span>
          )}
        </div>
        {detail.auth_warning && <p className="notice">{detail.auth_warning}</p>}
        {detail.oauth_client_secret_name && <p>Custom OAuth client · {detail.oauth_client_secret_name}</p>}
        <div className="line flex-wrap">
          {detail.oauth_scopes?.map((s) => (
            <Badge key={s} title={s} className="max-w-full truncate">
              {s.split("/").pop()}
            </Badge>
          ))}
        </div>
        <Button variant="bordered" onClick={() => go("keys")}>
          Manage secrets
        </Button>
      </section>
      <form
        className="space-y-5"
        onChange={() => notify("")}
        onSubmit={async (e) => {
          e.preventDefault();
          const data = new FormData(e.currentTarget);
          const raw = data.get("budget");
          const patterns = Object.fromEntries(
            rules.map((k) => [
              k,
              String(data.get(k))
                .split(",")
                .map((x) => x.trim())
                .filter(Boolean),
            ]),
          );
          notify("Saving…");
          try {
            await patch("/server", {
              id: app.id,
              max_response_chars: raw ? Number(raw) : null,
              ...patterns,
              agents: overrides,
            });
            await refreshAll();
            notify("Saved");
          } catch (e) {
            notify(String(e));
          }
        }}
      >
        <label className="line justify-between">
          Response budget in characters
          <Input
            className="max-w-44"
            type="number"
            name="budget"
            min="0"
            defaultValue={detail.max_response_chars ?? ""}
            placeholder="Use global limit"
          />
        </label>
        <section className="space-y-2">
          <h2>Pattern rules</h2>
          <p className="muted">Separate tool names with commas. Use * for wildcards. Exact names take priority.</p>
          {rules.map((k) => (
            <label key={k} className="line">
              <span className="w-24 capitalize">{k}</span>
              <Input name={k} defaultValue={detail[k].join(", ")} placeholder="No patterns" />
            </label>
          ))}
        </section>
        <section className="space-y-2">
          <h2>Agent overrides</h2>
          {Array.from(new Set([...agents, ...Object.keys(overrides)])).map((name) => {
            const row = overrides[name];
            return (
              <div className="line flex-wrap border-b border-divider py-2" key={name}>
                <span className="flex-1">{name}</span>
                <select
                  aria-label={name + " access"}
                  value={row?.enabled == null ? "" : String(row.enabled)}
                  onChange={(e) => change(name, { enabled: e.target.value ? e.target.value === "true" : null })}
                >
                  <option value="">Inherit access</option>
                  <option value="true">Enabled</option>
                  <option value="false">Disabled</option>
                </select>
                <select
                  aria-label={name + " writes"}
                  value={row?.mode ?? ""}
                  onChange={(e) => change(name, { mode: (e.target.value as ConfirmMode) || null })}
                >
                  <option value="">Inherit mode</option>
                  {Object.entries(modes).map(([v, t]) => (
                    <option key={v} value={v}>
                      {t}
                    </option>
                  ))}
                </select>
              </div>
            );
          })}
        </section>
        <div className="line justify-end">
          <span role="status">{status}</span>
          <Button disabled={status === "Saving…"} variant="solid" size="md">
            Save policy
          </Button>
        </div>
      </form>
    </div>
  );
}
