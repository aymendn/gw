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

const mainPane = () => document.getElementById("main");

export function scrollMainTop() {
  mainPane()?.scrollTo({ top: 0 });
}

export function pinHeading(heading: HTMLElement | null) {
  const pane = mainPane();
  if (!pane || !heading) return;
  const top =
    heading.getBoundingClientRect().bottom -
    pane.getBoundingClientRect().top +
    parseFloat(getComputedStyle(heading).marginBottom);
  if (top < 0) pane.scrollBy({ top });
}

/** Optional before-navigate guard (e.g., unsaved changes in a markdown editor). */
type Guard = (nextPath: string) => boolean;
let navGuard: Guard | null = null;
export function setNavigationGuard(guard: Guard | null) {
  navGuard = guard;
}

export function go(path: string, replace = false, force = false) {
  if (path === key) return;
  if (!force && navGuard && !navGuard(path)) return;
  const prevTop = current[0];
  const nextParts = path.split("/").filter(Boolean);
  const nextTop = nextParts[0];
  const url = path === "apps" ? location.pathname : `?p=${path}`;
  if (replace) history.replaceState(null, "", url);
  else history.pushState(null, "", url);
  current = nextParts;
  key = path;
  // Preserve master-list scroll position when opening/switching/closing side panels within the same top tab.
  if (prevTop !== nextTop && !replace) scrollMainTop();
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
