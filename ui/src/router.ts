import { useSyncExternalStore } from "react";

// The page's place, kept in `?p=apps/gmail` so back, forward and reload all work.
const listeners = new Set<() => void>();
const parse = (): string[] => {
  const q = new URLSearchParams(location.search);
  const p = location.hash === "#keys" ? "keys" : (q.get("p") ?? q.get("tab") ?? "apps");
  return p.split("/").filter(Boolean);
};
let current = parse();
let key = current.join("/");
const emit = () => listeners.forEach((l) => l());

function update() {
  current = parse();
  key = current.join("/");
  emit();
}
addEventListener("popstate", update);
addEventListener("hashchange", update);

export function go(path: string, replace = false) {
  if (path === key) return;
  const url = path === "apps" ? location.pathname : `?p=${path}`;
  if (replace) history.replaceState(null, "", url);
  else history.pushState(null, "", url);
  current = path.split("/").filter(Boolean);
  key = path;
  if (!path.startsWith("apps/add") && !replace) scrollTo(0, 0);
  emit();
}

/** One level up: `apps/gmail` -> `apps`. */
export const up = () => go(current.slice(0, -1).join("/") || "apps");

export function useRoute(): string[] {
  return useSyncExternalStore(
    (l) => {
      listeners.add(l);
      return () => listeners.delete(l);
    },
    () => current,
  );
}
