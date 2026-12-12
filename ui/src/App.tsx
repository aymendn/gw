import { Fragment, useEffect, useState } from "react";
import { Moon, Sun } from "lucide-react";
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
import Keys from "./views/Keys";
import ConfigView from "./views/Config";

const TABS = ["apps", "skills", "activity", "keys", "config"] as const;

function useTheme() {
  const initial = () => {
    try {
      const saved = localStorage.getItem("gw-theme");
      if (saved) return saved === "dark";
    } catch { /* fine */ }
    return matchMedia("(prefers-color-scheme: dark)").matches;
  };
  const [dark, setDark] = useState(initial);
  useEffect(() => {
    document.documentElement.classList.toggle("dark", dark);
  }, [dark]);
  const toggle = () => setDark((d) => {
    try { localStorage.setItem("gw-theme", d ? "light" : "dark"); } catch { /* fine */ }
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
    ["/skills", "/catalog", "/activity", "/keys", "/config"].forEach(prefetch);
    const idle = window.requestIdleCallback ?? ((f: () => void) => setTimeout(f, 300));
    idle(preloadEditor);
  }, []);
  useEffect(() => {
    state?.apps.forEach((a) => prefetch(`/app?name=${a.id}`));
  }, [state?.apps.length]); // eslint-disable-line react-hooks/exhaustive-deps

  useEffect(() => {
    const key = (e: KeyboardEvent) => {
      const typing = (e.target as HTMLElement).closest("input, textarea");
      if (e.key === "Escape" && !typing && route.length > 1 && route[0] !== "apps") return up();
      if (typing || e.metaKey || e.ctrlKey || e.altKey) return;
      const n = Number(e.key);
      if (n >= 1 && n <= TABS.length) go(TABS[n - 1]);
    };
    addEventListener("keydown", key);
    return () => removeEventListener("keydown", key);
  }, [route]);

  if (error?.status === 401) return <Locked />;

  const [tab, ...rest] = route;
  const on = state?.service.startsWith("running");

  return (
    <RunProvider>
      <div className="mx-auto flex min-h-dvh max-w-[960px] flex-col px-4 pb-40">
        <header className="sticky top-0 z-10 -mx-4 flex h-14 items-center gap-3 bg-background/80 px-4 backdrop-blur-xl">
          <div className="flex min-w-0 flex-1 items-baseline gap-1.5 font-mono text-[13px]">
            <button className="flex items-center gap-2 self-center font-semibold tracking-tight" onClick={() => go("apps")}>
              <Logo size={22} />gw
            </button>
            {route.map((seg, i) => (
              <Fragment key={i}>
                <span className="text-default-400">›</span>
                <button
                  className={cn("truncate", i === route.length - 1 ? "text-foreground" : "text-default-500 hover:text-foreground")}
                  onClick={() => go(route.slice(0, i + 1).join("/"))}
                >
                  {seg}
                </button>
              </Fragment>
            ))}
          </div>
          <nav className="flex gap-0.5 rounded-xl bg-default-100 p-[3px]">
            {TABS.map((t, i) => (
              <button
                key={t}
                onClick={() => go(t)}
                className={cn(
                  "group flex h-7 items-center gap-1.5 rounded-[9px] px-3 text-[12px] font-medium text-default-500 hover:text-foreground",
                  tab === t && "bg-content1 text-foreground shadow-card dark:bg-default-300/70",
                )}
              >
                {t}
                <kbd className={cn("hidden font-mono text-[10px] text-default-400 sm:inline", tab !== t && "opacity-0 group-hover:opacity-100")}>{i + 1}</kbd>
              </button>
            ))}
          </nav>
          <div className="flex flex-1 items-center justify-end gap-1.5">
            <span className="hidden items-center gap-1.5 font-mono text-[11px] text-default-500 sm:flex" title={state?.service}>
              <span className={cn("size-1.5 rounded-full", on ? "bg-success shadow-[0_0_6px] shadow-success" : "bg-default-300")} />
              {on ? "on" : "idle"}
            </span>
            <Button variant="light" size="icon" onClick={toggleTheme} aria-label="theme">
              {dark ? <Sun /> : <Moon />}
            </Button>
          </div>
        </header>

        <main key={tab} className="mt-3 animate-page">
          {tab === "apps" && <Apps state={state} route={rest} />}
          {tab === "skills" && <SkillsView name={rest.join("/") || null} />}
          {tab === "activity" && <Activity />}
          {tab === "keys" && <Keys />}
          {tab === "config" && <ConfigView />}
          {!TABS.includes(tab as (typeof TABS)[number]) && <Apps state={state} route={[]} />}
        </main>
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
