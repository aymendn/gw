import { useEffect, useState } from "react";
import { Blocks, BookOpen, Bot, Activity as Pulse, Settings, ArrowUpRight, Moon, Sun } from "lucide-react";
import { prefetch, useApi, type State } from "./api";
import { RunProvider } from "./run";
import { preloadEditor } from "./components/code";
import { go, up, useRoute } from "./router";
import { cn } from "./lib/utils";
import { Button } from "./components/ui/button";
import { Logo } from "./components/Logo";
import Apps from "./views/Apps";
import SkillsView from "./views/Skills";
import Activity from "./views/Activity";
import Agents from "./views/Agents";
import ConfigView from "./views/Config";

const TABS = ["apps", "skills", "agents", "activity", "config"] as const;
const GITHUB_URL = "https://github.com/aymendn/gw";

function GitHubIcon({ className }: { className?: string }) {
  return (
    <svg viewBox="0 0 16 16" fill="currentColor" className={className} aria-hidden>
      <path d="M8 0C3.58 0 0 3.58 0 8c0 3.54 2.29 6.53 5.47 7.59.4.07.55-.17.55-.38 0-.19-.01-.82-.01-1.49-2.01.37-2.53-.49-2.69-.94-.09-.23-.48-.94-.82-1.13-.28-.15-.68-.52-.01-.53.63-.01 1.08.58 1.23.82.72 1.21 1.87.87 2.33.66.07-.52.28-.87.51-1.07-1.78-.2-3.64-.89-3.64-3.95 0-.87.31-1.59.82-2.15-.08-.2-.36-1.02.08-2.12 0 0 .67-.21 2.2.82.64-.18 1.32-.27 2-.27s1.36.09 2 .27c1.53-1.04 2.2-.82 2.2-.82.44 1.1.16 1.92.08 2.12.51.56.82 1.27.82 2.15 0 3.07-1.87 3.75-3.65 3.95.29.25.54.73.54 1.48 0 1.07-.01 1.93-.01 2.2 0 .21.15.46.55.38A8.01 8.01 0 0 0 16 8c0-4.42-3.58-8-8-8Z" />
    </svg>
  );
}

function useTheme() {
  const initial = () => {
    try {
      const saved = localStorage.getItem("gw-theme");
      if (saved) return saved === "dark";
    } catch {
      /* fine */
    }
    return matchMedia("(prefers-color-scheme: dark)").matches;
  };
  const [dark, setDark] = useState(initial);
  useEffect(() => {
    document.documentElement.classList.toggle("dark", dark);
  }, [dark]);
  const toggle = () =>
    setDark((d) => {
      try {
        localStorage.setItem("gw-theme", d ? "light" : "dark");
      } catch {
        /* fine */
      }
      return !d;
    });
  return [dark, toggle] as const;
}

export default function App() {
  const route = useRoute();
  const [dark, toggleTheme] = useTheme();
  const { data: state, error } = useApi<State>("/state", 2000);

  // Everything else is small and local: load it now so no page waits later.
  useEffect(() => {
    ["/agents", "/skills", "/catalog", "/activity", "/keys", "/config", "/settings"].forEach(prefetch);
    const idle = window.requestIdleCallback ?? ((f: () => void) => setTimeout(f, 300));
    idle(preloadEditor);
  }, []);
  useEffect(() => {
    state?.apps.forEach((a) => prefetch(`/app?name=${a.id}`));
  }, [state?.apps.length]); // eslint-disable-line react-hooks/exhaustive-deps

  useEffect(() => {
    const key = (e: KeyboardEvent) => {
      if (e.defaultPrevented || document.querySelector('[role="dialog"], [role="menu"], [role="listbox"]')) return;
      const target = e.target as HTMLElement;
      const group = target.closest('[role="radiogroup"], [role="tablist"]');
      if (group && ["ArrowLeft", "ArrowRight", "Home", "End"].includes(e.key)) {
        const items = Array.from(group.querySelectorAll<HTMLButtonElement>("button:enabled"));
        const offset = e.key === "ArrowLeft" ? -1 : 1;
        const index = (items.indexOf(target as HTMLButtonElement) + offset + items.length) % items.length;
        const next = items[e.key === "Home" ? 0 : e.key === "End" ? items.length - 1 : index];
        e.preventDefault();
        next?.focus();
        // Access choices require explicit activation. Moving focus must not grant permissions.
        if (group.getAttribute("role") === "tablist") next?.click();
        return;
      }
      const typing = target.closest("input, textarea, select, [contenteditable]");
      if (e.key === "Escape" && !typing && route.length > 1 && (route[0] !== "apps" || route[1] !== "add")) {
        return route[0] === "skills" ? go("skills") : up();
      }
      if (typing || e.metaKey || e.ctrlKey || e.altKey) return;
      const n = Number(e.key);
      if (n >= 1 && n <= TABS.length) go(TABS[n - 1]);
    };
    addEventListener("keydown", key);
    return () => removeEventListener("keydown", key);
  }, [route]);

  if (error?.status === 401) return <Locked />;

  const [page, ...rest] = route;
  const tab = page === "keys" ? "config" : page;
  const on = state?.service.startsWith("running");

  return (
    <RunProvider>
      <div className="min-h-dvh md:flex bg-default-100">
        <header className="flex flex-wrap items-center gap-3 p-3 md:sticky md:top-0 md:h-dvh md:w-[clamp(210px,17.4vw,300px)] md:shrink-0 md:flex-col md:flex-nowrap md:items-stretch md:overflow-y-auto md:overscroll-contain md:pt-8">
          <button className="flex items-center gap-2 px-3 text-base font-medium" onClick={() => go("apps")}>
            <Logo size={21} /> gw
          </button>
          <nav className="flex w-full gap-0.5 max-md:order-last max-md:justify-between md:mt-6 md:flex-col">
            {TABS.map((t, i) => (
              <button
                key={t}
                aria-current={tab === t ? "page" : undefined}
                onClick={() => go(t)}
                className={cn(
                  "group capitalize flex h-10 max-sm:px-1.5 items-center gap-2.5 rounded-[10px] px-3 text-[13.5px] max-sm:text-[12px] hover:bg-default-200/60",
                  tab === t && "bg-default-200",
                )}
              >
                {[Blocks, BookOpen, Bot, Pulse, Settings].map((Icon, index) => index === i && <Icon key={t} className="size-4 max-md:hidden" />)}
                {t}
                {t === "agents" && !!state?.agent_conflicts && (
                  <span className="rounded-full bg-warning/15 text-warning-ink px-1.5">
                    {state.agent_conflicts}
                  </span>
                )}
                <kbd
                  className={cn(
                    "ml-auto hidden font-mono text-[10px] text-default-400 md:inline",
                    tab !== t && "opacity-0 group-hover:opacity-100",
                  )}
                >
                  {i + 1}
                </kbd>
              </button>
            ))}
          </nav>
          <div className="flex items-center justify-end gap-1.5 max-md:ml-auto md:mt-auto md:justify-between">
            <span
              className="hidden items-center gap-1.5 font-mono text-[11px] text-default-500 sm:flex"
              title={state?.service}
            >
              <span
                className={cn(
                  "size-1.5 rounded-full",
                  on ? "bg-success shadow-[0_0_6px] shadow-success" : "bg-default-300",
                )}
              />
              {on ? "on" : "idle"}
            </span>
            <Button variant="light" size="sm" className="rounded-lg px-2" asChild>
              <a href={GITHUB_URL} target="_blank" rel="noopener noreferrer" title="Star gw on GitHub">
                <GitHubIcon className="size-3.5" />
                <span className="hidden md:inline">GitHub</span>
                <ArrowUpRight className="size-3 opacity-60" />
              </a>
            </Button>
            <Button variant="light" size="icon" onClick={toggleTheme} aria-label="theme">
              {dark ? <Sun /> : <Moon />}
            </Button>
          </div>
        </header>

        <main key={page} className="relative min-w-0 flex-1 rounded-xl bg-background px-4 pt-7 pb-10 sm:px-7 md:px-10 md:pt-[clamp(64px,10dvh,98px)] md:pb-6"><div className="mx-auto max-w-[820px]">
          {error && (
            <p role="alert" className="notice">
              {error.message}
            </p>
          )}
          {tab !== "apps" && tab !== "skills" && (
            <div className="mb-7">
              <h1 className="text-2xl font-medium capitalize tracking-tight">{tab}</h1>
              {tab === "agents" && <p className="mt-1 text-default-500">Connect AI coding tools and MCP clients to gw</p>}
              {tab === "activity" && <p className="mt-1 text-default-500">Recent tool calls made through your gateway</p>}
              {tab === "config" && <p className="mt-1 text-default-500">Control agent behavior, service limits, config file and secrets</p>}
            </div>
          )}
          {tab === "apps" && <Apps state={state} route={rest} />}
          {tab === "skills" && <SkillsView name={rest.join("/") || null} />}
          {tab === "activity" && <Activity />}
          {tab === "agents" && <Agents />}
          {tab === "config" && <ConfigView secrets={page === "keys"} />}
          {!TABS.includes(tab as (typeof TABS)[number]) && <Apps state={state} route={[]} />}
        </div></main>
      </div>
    </RunProvider>
  );
}

function Locked() {
  return (
    <div className="grid min-h-dvh place-items-center px-4">
      <div className="w-full max-w-sm rounded-2xl bg-content1 p-6 font-mono text-[12.5px] shadow-card">
        <Logo size={28} className="mb-4" />
        <div className="mb-3 text-default-500">This page opens from your terminal:</div>
        <div className="rounded-xl bg-term px-3.5 py-2.5 text-zinc-200">
          <span className="text-zinc-500">$ </span>gw ui
        </div>
      </div>
    </div>
  );
}
