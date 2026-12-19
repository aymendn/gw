import { motion } from "motion/react";
import { Activity as Pulse, ArrowUpRight, Blocks, BookOpen, Bot, Moon, Settings, Sun } from "lucide-react";
import { go } from "@/router";
import { cn } from "@/lib/utils";
import { Logo } from "@/components/Logo";
import { Button } from "@/components/ui/button";
import type { State } from "@/api";

export const NAV_TABS = [
  { id: "apps", label: "Apps", icon: Blocks },
  { id: "skills", label: "Skills", icon: BookOpen },
  { id: "agents", label: "Agents", icon: Bot },
  { id: "activity", label: "Activity", icon: Pulse },
  { id: "config", label: "Config", icon: Settings },
] as const;

export type NavTab = (typeof NAV_TABS)[number]["id"];

const GITHUB_URL = "https://github.com/aymendn/gw";

function GitHubIcon({ className }: { className?: string }) {
  return (
    <svg viewBox="0 0 16 16" fill="currentColor" className={className} aria-hidden>
      <path d="M8 0C3.58 0 0 3.58 0 8c0 3.54 2.29 6.53 5.47 7.59.4.07.55-.17.55-.38 0-.19-.01-.82-.01-1.49-2.01.37-2.53-.49-2.69-.94-.09-.23-.48-.94-.82-1.13-.28-.15-.68-.52-.01-.53.63-.01 1.08.58 1.23.82.72 1.21 1.87.87 2.33.66.07-.52.28-.87.51-1.07-1.78-.2-3.64-.89-3.64-3.95 0-.87.31-1.59.82-2.15-.08-.2-.36-1.02.08-2.12 0 0 .67-.21 2.2.82.64-.18 1.32-.27 2-.27s1.36.09 2 .27c1.53-1.04 2.2-.82 2.2-.82.44 1.1.16 1.92.08 2.12.51.56.82 1.27.82 2.15 0 3.07-1.87 3.75-3.65 3.95.29.25.54.73.54 1.48 0 1.07-.01 1.93-.01 2.2 0 .21.15.46.55.38A8.01 8.01 0 0 0 16 8c0-4.42-3.58-8-8-8Z" />
    </svg>
  );
}

export function TopNav({
  activeTab,
  state,
  dark,
  onToggleTheme,
}: {
  activeTab: NavTab;
  state?: State;
  dark: boolean;
  onToggleTheme: () => void;
}) {
  const on = state?.service.startsWith("running");

  return (
    <header className="shrink-0 px-2.5 pt-2 pb-2 md:px-3.5 md:pt-2.5 md:pb-2.5">
      <div className="mx-auto flex flex-wrap items-center justify-between gap-x-3 gap-y-2">
        {/* Left: Brand mark */}
        <div className="flex min-w-0 items-center md:flex-1">
          <button
            type="button"
            onClick={() => go("apps")}
            className="flex items-center gap-2 rounded-full px-2 py-1 text-[15px] font-semibold tracking-tight transition-colors hover:bg-foreground/[0.05] dark:hover:bg-white/[0.06]"
          >
            <Logo size={22} />
            <span>gw</span>
          </button>
        </div>

        {/* Center: Floating pill navigation bar */}
        <nav
          aria-label="Primary"
          className="order-last flex w-full items-center justify-center md:order-none md:w-auto"
        >
          <div className="relative flex w-full items-center justify-between gap-0.5 overflow-x-auto rounded-full bg-foreground/[0.05] p-1 [scrollbar-width:none] sm:w-auto sm:justify-center dark:bg-white/[0.06]">
            {NAV_TABS.map((item, i) => {
              const Icon = item.icon;
              const isActive = activeTab === item.id;
              const conflicts = item.id === "agents" ? (state?.agent_conflicts ?? 0) : 0;
              return (
                <button
                  key={item.id}
                  type="button"
                  aria-current={isActive ? "page" : undefined}
                  onClick={() => go(item.id)}
                  className={cn(
                    "group relative z-[1] flex h-8 flex-1 items-center justify-center gap-1.5 rounded-full px-2.5 text-[13px] font-medium whitespace-nowrap transition-colors duration-150 outline-none sm:flex-none sm:px-3.5",
                    isActive ? "text-foreground" : "text-default-500 hover:text-foreground",
                  )}
                >
                  {isActive && (
                    <motion.span
                      layoutId="topnav-active-pill"
                      transition={{ type: "spring", stiffness: 500, damping: 36, mass: 0.8 }}
                      className="absolute inset-0 -z-10 rounded-full bg-content1 shadow-raised dark:bg-default-200"
                    />
                  )}
                  <Icon
                    className={cn(
                      "size-3.5 shrink-0 transition-colors max-[400px]:hidden",
                      isActive ? "text-foreground" : "text-default-400 group-hover:text-foreground",
                    )}
                  />
                  <span>{item.label}</span>
                  {conflicts > 0 && (
                    <span className="inline-flex h-4 min-w-4 items-center justify-center rounded-full bg-warning/20 px-1 text-[10.5px] font-semibold text-warning-ink tabular-nums">
                      {conflicts}
                    </span>
                  )}
                  <kbd
                    className={cn(
                      "hidden font-mono text-[10px] text-default-400 transition-opacity lg:inline",
                      isActive ? "opacity-55" : "opacity-0 group-hover:opacity-65",
                    )}
                  >
                    {i + 1}
                  </kbd>
                </button>
              );
            })}
          </div>
        </nav>

        {/* Right: Service status, GitHub, Theme */}
        <div className="flex items-center justify-end gap-1.5 md:flex-1">
          <span
            className="hidden h-8 items-center gap-1.5 rounded-full bg-content1/85 px-3 font-mono text-[11px] text-default-500 shadow-raised sm:inline-flex dark:bg-content1"
            title={state?.service ?? "Gateway status"}
          >
            <span
              className={cn(
                "size-1.5 rounded-full",
                on ? "bg-success shadow-[0_0_7px] shadow-success" : "bg-default-300",
              )}
            />
            {on ? "running" : "idle"}
          </span>
          <Button variant="light" size="sm" className="px-2.5" asChild>
            <a href={GITHUB_URL} target="_blank" rel="noopener noreferrer" title="Star gw on GitHub">
              <GitHubIcon className="size-3.5" />
              <span className="hidden lg:inline">GitHub</span>
              <ArrowUpRight className="size-3 opacity-60" />
            </a>
          </Button>
          <Button variant="light" size="icon" onClick={onToggleTheme} aria-label={dark ? "Switch to light mode" : "Switch to dark mode"}>
            {dark ? <Sun className="size-4" /> : <Moon className="size-4" />}
          </Button>
        </div>
      </div>
    </header>
  );
}
