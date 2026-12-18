import { useCallback, useEffect, useRef, useState, useSyncExternalStore } from "react";

// The token arrives once in the link's #fragment (never sent to a server), then lives
// in this tab only.
const KEY = "gw-token";
if (location.hash.length > 8) {
  try {
    sessionStorage.setItem(KEY, location.hash.slice(1));
  } catch {
    /* private mode */
  }
  history.replaceState(null, "", location.pathname + location.search);
}
let memory = "";
function token(): string {
  try {
    return sessionStorage.getItem(KEY) ?? memory;
  } catch {
    return memory;
  }
}
if (!memory) memory = token();

export class ApiError extends Error {
  constructor(
    message: string,
    readonly status: number,
  ) {
    super(message);
  }
}

export async function api<T>(path: string, init: RequestInit = {}): Promise<T> {
  const res = await fetch(`/api${path}`, {
    ...init,
    headers: { "content-type": "application/json", "x-gw-token": token(), ...init.headers },
  });
  const body = await res.json().catch(() => ({}));
  if (!res.ok) throw new ApiError(body.error ?? res.statusText, res.status);
  return body as T;
}

export const patch = <T>(path: string, body: unknown) =>
  api<T>(path, { method: "PATCH", body: JSON.stringify(body) });
export const put = <T>(path: string, body: unknown) => api<T>(path, { method: "PUT", body: JSON.stringify(body) });
export const post = <T>(path: string, body: unknown) =>
  api<T>(path, { method: "POST", body: JSON.stringify(body) });
export const del = <T>(path: string) => api<T>(path, { method: "DELETE" });

// A tiny cache: what was loaded once shows at once, and is refreshed behind it.
const cache = new Map<string, unknown>();
const listeners = new Set<() => void>();
let version = 0;
function bump() {
  version++;
  listeners.forEach((l) => l());
}
function subscribe(l: () => void) {
  listeners.add(l);
  return () => listeners.delete(l);
}

export function useApi<T>(path: string | null, every?: number) {
  useSyncExternalStore(subscribe, () => version);
  const [error, setError] = useState<ApiError | null>(null);
  const alive = useRef(true);
  const load = useCallback(async () => {
    if (!path) return;
    try {
      cache.set(path, await api<T>(path));
      setError(null);
      bump();
    } catch (e) {
      if (alive.current) setError(e as ApiError);
    }
  }, [path]);
  useEffect(() => {
    alive.current = true;
    load();
    if (!every)
      return () => {
        alive.current = false;
      };
    const t = setInterval(() => document.visibilityState === "visible" && load(), every);
    return () => {
      alive.current = false;
      clearInterval(t);
    };
  }, [load, every]);
  return { data: (path ? cache.get(path) : undefined) as T | undefined, error, reload: load };
}

/** Load into the cache ahead of time, so the next page shows at once. */
export async function prefetch(path: string) {
  if (cache.has(path)) return;
  try {
    cache.set(path, await api(path));
    bump();
  } catch {
    /* it loads when shown */
  }
}

export function setCached(path: string, value: unknown) {
  cache.set(path, value);
  bump();
}

/** Refresh everything shown. */
export async function refreshAll() {
  await Promise.all(
    [...cache.keys()].map(async (p) => {
      try {
        cache.set(p, await api(p));
      } catch {
        /* keep what we had */
      }
    }),
  );
  bump();
}

export type AppRow = {
  identity: string | null;
  category: string;
  community: string | null;
  auth_kind: "oauth" | "key" | "local" | "none";
  auth_warning: string | null;
  auth_expires_at: number | null;
  id: string;
  app: string;
  accounts: number;
  alias: string | null;
  default: boolean;
  title: string | null;
  about: string | null;
  icon_url: string | null;
  enabled: boolean;
  running: boolean;
  state: string;
  tools: number | null;
  skills: number;
  problem: string | null;
};
export type UseWhen = "asked" | "relevant";
export type ConfirmMode = "dialog" | "deny" | "off";
export type Settings = {
  use_when: UseWhen;
  confirm: ConfirmMode;
  idle_minutes: number;
  remote_idle_minutes: number;
  max_response_chars: number;
  exit_minutes: number;
  path: string[];
};
export type State = {
  agent_conflicts: number;
  service: string;
  notices: string[];
  apps: AppRow[];
  use_when: UseWhen;
};
export type CatalogApp = {
  name: string;
  title: string;
  about: string;
  tags: string;
  category: string;
  auth_kind: "oauth" | "key" | "local";
  community: string | null;
  setup: string[];
  credential: string | null;
  skills_count: number;
  account_count: number;
  added: boolean;
};
export type SkillItem = { name: string; about: string };
export type SkillApp = {
  app: string;
  title: string | null;
  notes: boolean;
  skills: SkillItem[];
  offered: SkillItem[];
  missing: string[];
};
export type Skills = { apps: SkillApp[]; general: SkillItem[] };
export type Entry = {
  at: number;
  client: string;
  tool: string;
  args: string[];
  result: string;
  ms: number;
  bytes_in?: number;
  bytes_out?: number;
  truncated?: boolean;
  error_kind?: string;
  policy_reason?: string;
};
export type Rule = "free" | "asks" | "blocked";
/** `by`: who set the rule (this tool by name, or a pattern); `auto`: what it is without rules
 * (reads run, writes follow the gateway's mode); `write`: it may send, change or delete. */
export type Tool = {
  name: string;
  about: string;
  rule: Rule;
  by: "you" | "pattern" | null;
  auto: Rule;
  write: boolean;
  input_schema?: Record<string, unknown>;
};
export type AgentOverride = {
  enabled?: boolean | null;
  mode?: ConfirmMode | null;
  allow: string[];
  confirm: string[];
  deny: string[];
};
export type AgentConflict = { file: string; summary: string; fixable: boolean };
export type DuplicateMcp = {
  name: string;
  source: string;
  url: string | null;
  command: string | null;
  args: string[];
};
export type AgentStatus = {
  id: string;
  name: string;
  installed: boolean;
  connected: boolean;
  skill_installed: boolean;
  config_path: string | null;
  conflicts: AgentConflict[];
  duplicate_mcps: DuplicateMcp[];
};
export type AgentsResponse = { gw_command: string; agents: AgentStatus[] };
export type AppDetail = {
  identity: string | null;
  max_response_chars: number | null;
  oauth_client_secret_name: string | null;
  oauth_scopes: string[];
  auth_warning: string | null;
  auth_expires_at: number | null;
  has_refresh_token: boolean;
  agents: Record<string, AgentOverride>;
  allow: string[];
  confirm: string[];
  deny: string[];
  source: string;
  local: boolean;
  mode: ConfirmMode;
  tools: Tool[];
  calls: Entry[];
};
export type Job = { cmd: string; output: string; done: boolean; ok: boolean };

/** The `gw …` command a problem says to run, if the page may run it. */
export function fixOf(problem: string | null): string[] | null {
  const m = problem?.match(/`gw ([^`]+)`/);
  if (!m) return null;
  const args = m[1].trim().split(/\s+/);
  return ["auth", "index", "add", "secret"].includes(args[0]) ? args : null;
}

export function ago(at: number): string {
  const s = Math.max(0, Math.floor(Date.now() / 1000) - at);
  if (s < 60) return `${s}s`;
  if (s < 3600) return `${Math.floor(s / 60)}m`;
  if (s < 86400) return `${Math.floor(s / 3600)}h`;
  return `${Math.floor(s / 86400)}d`;
}

export function dotOf(a: AppRow): "off" | "bad" | "live" | "ok" {
  if (!a.enabled || (a.tools === null && !a.problem)) return "off";
  if (a.problem || a.auth_warning) return "bad";
  return a.running ? "live" : "ok";
}

export const plural = (n: number, one: string) => `${n} ${one}${n === 1 ? "" : "s"}`;
