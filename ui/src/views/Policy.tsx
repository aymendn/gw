import { Select } from "@/components/ui/select";
import { useState } from "react";
import { Check, Save } from "lucide-react";
import { patch, refreshAll, type AgentOverride, type AppDetail, type AppRow, type ConfirmMode } from "@/api";
import { cn } from "@/lib/utils";
import { Input } from "@/components/ui/input";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Reconnect, Status } from "./Shared";
import { go } from "@/router";

const modes = { deny: "Read-only", dialog: "Ask me", off: "Auto-accept" };
const agents = ["claude-code", "codex", "cursor", "opencode", "antigravity"];
const rules = ["allow", "confirm", "deny"] as const;

export default function Policy({ app, detail }: { app: AppRow; detail: AppDetail }) {
  const [overrides, set] = useState(detail.agents ?? {});
  const [status, notify] = useState("");
  const expiry = app.auth_expires_at ?? detail.auth_expires_at;
  const minutes = expiry ? Math.ceil((expiry - Date.now() / 1000) / 60) : null;

  function change(name: string, delta: Partial<AgentOverride>) {
    notify("");
    const current = overrides[name] ?? { allow: [], confirm: [], deny: [] };
    set({ ...overrides, [name]: { ...current, ...delta } });
  }

  return (
    <div className="space-y-6">
      <section className="space-y-3 rounded-2xl border border-divider bg-content1 p-4 sm:p-5">
        <div className="line flex-wrap">
          <h2 className="flex-1 text-[14.5px]">Authentication</h2>
          <Status rows={[app]} />
          <Reconnect app={app} long />
        </div>
        <div className="line flex-wrap">
          <Badge>{{ oauth: "OAuth", local: "Local", key: "API key", none: "No credentials" }[app.auth_kind]}</Badge>
          {detail.has_refresh_token && <Badge tone="success">Refresh token</Badge>}
          {minutes !== null && (
            <span className="muted">{minutes <= 0 ? "Expired" : "Expires in " + minutes + " min"}</span>
          )}
        </div>
        {detail.auth_warning && <p className="notice">{detail.auth_warning}</p>}
        {detail.oauth_client_secret_name && (
          <p className="text-[13px] text-default-500">Custom OAuth client · {detail.oauth_client_secret_name}</p>
        )}
        {!!detail.oauth_scopes?.length && (
          <div className="line flex-wrap">
            {detail.oauth_scopes.map((s) => (
              <Badge key={s} title={s} className="max-w-full truncate">
                {s.split("/").pop()}
              </Badge>
            ))}
          </div>
        )}
        <div className="pt-1">
          <Button variant="bordered" onClick={() => go("keys")}>
            Manage secrets
          </Button>
        </div>
      </section>

      <form
        className="space-y-6"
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
        <div className="rounded-2xl border border-divider bg-content1 p-4 sm:p-5">
          <label className="line flex-wrap justify-between gap-3">
            <span className="text-[13.5px] font-medium">Response budget in characters</span>
            <Input
              className="max-w-44"
              type="number"
              name="budget"
              min="0"
              defaultValue={detail.max_response_chars ?? ""}
              placeholder="Use global limit"
            />
          </label>
        </div>

        <section className="space-y-3 rounded-2xl border border-divider bg-content1 p-4 sm:p-5">
          <div>
            <h2 className="text-[14.5px]">Pattern rules</h2>
            <p className="muted mt-0.5">
              Separate tool names with commas. Use * for wildcards. Exact names take priority.
            </p>
          </div>
          <div className="space-y-2.5 pt-1">
            {rules.map((k) => (
              <label key={k} className="line">
                <span className="w-20 text-[13px] font-medium capitalize text-default-500">{k}</span>
                <Input name={k} defaultValue={detail[k].join(", ")} placeholder="No patterns" />
              </label>
            ))}
          </div>
        </section>

        <section className="space-y-2 rounded-2xl border border-divider bg-content1 p-4 sm:p-5">
          <h2 className="mb-1 text-[14.5px]">Agent overrides</h2>
          <div className="divide-y divide-divider">
            {Array.from(new Set([...agents, ...Object.keys(overrides)])).map((name) => {
              const row = overrides[name];
              return (
                <div className="line flex-wrap py-2.5 first:pt-1 last:pb-0" key={name}>
                  <span className="flex-1 text-[13.5px] font-medium max-sm:basis-full">{name}</span>
                  <Select
                    label={name + " access"}
                    value={row?.enabled == null ? "" : String(row.enabled)}
                    options={[
                      ["", "Inherit access"],
                      ["true", "Enabled"],
                      ["false", "Disabled"],
                    ]}
                    onChange={(v) => change(name, { enabled: v ? v === "true" : null })}
                  />
                  <Select
                    label={name + " writes"}
                    value={row?.mode ?? ""}
                    options={[["", "Inherit mode"], ...Object.entries(modes)]}
                    onChange={(v) => change(name, { mode: (v as ConfirmMode) || null })}
                  />
                </div>
              );
            })}
          </div>
        </section>

        <div className="line justify-end">
          <span
            role="status"
            className={cn(
              "inline-flex items-center gap-1 text-xs",
              status === "Saved" ? "text-success-ink" : "text-default-500",
            )}
          >
            {status === "Saved" && <Check className="size-3.5" />}
            {status}
          </span>
          <Button disabled={status === "Saving…"} variant="solid" size="md">
            <Save className="size-3.5" />
            Save policy
          </Button>
        </div>
      </form>
    </div>
  );
}
