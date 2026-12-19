import { useEffect, useState } from "react";
import { MotionConfig } from "motion/react";
import { prefetch, useApi, type State } from "./api";
import { RunProvider } from "./run";
import { preloadEditor } from "./components/code";
import { go, up, useRoute } from "./router";
import { Logo } from "./components/Logo";
import { TopNav, NAV_TABS, type NavTab } from "./components/TopNav";
import Apps from "./views/Apps";
import SkillsView from "./views/Skills";
import Activity from "./views/Activity";
import Agents from "./views/Agents";
import ConfigView from "./views/Config";

const TAB_IDS = NAV_TABS.map((t) => t.id);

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
      const typing = target.closest("input, textarea, select, [contenteditable], .cm-editor");
      if (e.key === "Escape" && !typing && route.length > 1 && (route[0] !== "apps" || route[1] !== "add")) {
        return route[0] === "skills" ? go("skills") : up();
      }
      if (typing || e.metaKey || e.ctrlKey || e.altKey) return;
      const n = Number(e.key);
      if (n >= 1 && n <= TAB_IDS.length) go(TAB_IDS[n - 1]);
    };
    addEventListener("keydown", key);
    return () => removeEventListener("keydown", key);
  }, [route]);

  if (error?.status === 401) return <Locked />;

  const [page, ...rest] = route;
  const resolved = page === "keys" ? "config" : page;
  const tab: NavTab = TAB_IDS.includes(resolved as NavTab) ? (resolved as NavTab) : "apps";
  const isSplitTab = tab === "apps" || tab === "skills";

  return (
    <MotionConfig reducedMotion="user">
      <RunProvider>
        <div className="flex h-dvh flex-col overflow-hidden bg-frame">
          <TopNav activeTab={tab} state={state} dark={dark} onToggleTheme={toggleTheme} />

          <div className="min-h-0 min-w-0 flex-1 px-2 pb-2 md:px-3 md:pb-3">
            {isSplitTab ? (
              <div className="flex h-full min-h-0 w-full flex-col">
                {error && (
                  <p role="alert" className="notice mb-2 shrink-0">
                    {error.message}
                  </p>
                )}
                <div className="min-h-0 flex-1">
                  {tab === "apps" && <Apps state={state} route={rest} />}
                  {tab === "skills" && <SkillsView name={rest.join("/") || null} />}
                </div>
              </div>
            ) : (
              <main
                id="main"
                key={tab}
                className="relative h-full min-h-0 w-full overflow-x-hidden overflow-y-auto overscroll-contain rounded-2xl bg-background shadow-panel"
              >
                <div className="mx-auto max-w-[900px] px-5 pt-7 pb-12 sm:px-8 md:px-10 md:pt-9 animate-page">
                  {error && (
                    <p role="alert" className="notice mb-6">
                      {error.message}
                    </p>
                  )}
                  <div className="mb-7">
                    <h1 className="text-[22px] font-semibold capitalize tracking-tight">{tab}</h1>
                    {tab === "agents" && (
                      <p className="mt-1 text-[13.5px] text-default-500">
                        Connect AI coding tools and MCP clients to gw
                      </p>
                    )}
                    {tab === "activity" && (
                      <p className="mt-1 text-[13.5px] text-default-500">
                        Recent tool calls made through your gateway
                      </p>
                    )}
                    {tab === "config" && (
                      <p className="mt-1 text-[13.5px] text-default-500">
                        Control agent behavior, service limits, config file and secrets
                      </p>
                    )}
                  </div>
                  {tab === "activity" && <Activity />}
                  {tab === "agents" && <Agents />}
                  {tab === "config" && <ConfigView secrets={page === "keys"} />}
                </div>
              </main>
            )}
          </div>
        </div>
      </RunProvider>
    </MotionConfig>
  );
}

function Locked() {
  return (
    <div className="grid min-h-dvh place-items-center bg-frame px-4">
      <div className="w-full max-w-sm rounded-3xl bg-content1 p-7 font-mono text-[12.5px] shadow-panel">
        <Logo size={28} className="mb-4" />
        <div className="mb-3 text-default-500">This page opens from your terminal:</div>
        <div className="rounded-xl bg-term px-3.5 py-2.5 text-zinc-200">
          <span className="text-zinc-500">$ </span>gw ui
        </div>
      </div>
    </div>
  );
}
