import { createContext, lazy, Suspense, useCallback, useContext, useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { Check, ChevronDown, Eraser, SquareTerminal, X } from "lucide-react";
import { api, post, refreshAll, type Job } from "./api";
import { cn } from "./lib/utils";
import type { Feed } from "./terminal/Xterm";

const load = () => import("./terminal/Xterm");
const Xterm = lazy(load);
export const preloadTerminal = () => { load(); };

type Run = (args: string[], jobId?:number) => Promise<Job>;
type Status = { cmd: string; done: boolean; ok: boolean };
const RunContext = createContext<Run>(async () => ({ cmd: "", output: "", done: true, ok: false }));
export const useRun = () => useContext(RunContext);

const DIM = "\x1b[90m", BLUE = "\x1b[94m", RED = "\x1b[31m", RESET = "\x1b[0m";

/** Runs `gw …` in the background and shows it in a terminal docked at the bottom. */
export function RunProvider({ children }: { children: ReactNode }) {
  const [open, setOpen] = useState(false);
  const [used, setUsed] = useState(false);
  const [last, setLast] = useState<Status | null>(null);
  const running = useRef(0);
  const pinned = useRef(false);
  const timers = useRef(new Set<number>());

  // Everything printed so far, and who's listening: the terminal can mount late.
  const feed = useMemo<Feed & { write: (s: string) => void; clear: () => void }>(() => {
    let past = "";
    const listeners = new Set<(s: string) => void>();
    return {
      past: () => past,
      subscribe: (f) => { listeners.add(f); return () => { listeners.delete(f); }; },
      write: (s) => { past += s; listeners.forEach((f) => f(s)); },
      clear: () => { past = ""; listeners.forEach((f) => f("\x1b[2J\x1b[3J\x1b[H")); },
    };
  }, []);

  const later = (f: () => void, ms: number) => {
    const t = window.setTimeout(() => { timers.current.delete(t); f(); }, ms);
    timers.current.add(t);
  };

  const run = useCallback<Run>(async (args,jobId) => {
    const cmd = `gw ${args.join(" ")}`;
    setUsed(true);
    setOpen(true);
    feed.write(`${BLUE}❯${RESET} ${cmd}\n`);
    setLast({ cmd, done: false, ok: false });
    let id: number;
    try {
      if(jobId!==undefined) id=jobId; else ({ id } = await post<{ id: number }>("/run", { args }));
    } catch (e) {
      const message = (e as Error).message;
      feed.write(`${RED}${message}${RESET}\n\n`);
      setLast({ cmd, done: true, ok: false });
      return { cmd, output: message, done: true, ok: false };
    }
    running.current++;
    let shown = 0;
    return new Promise<Job>((resolve) => {
      const tick = async () => {
        try {
          const job = await api<Job>(`/run/${id}`);
          if (job.output.length > shown) {
            feed.write(job.output.slice(shown));
            shown = job.output.length;
          }
          if (job.done) {
            running.current--;
            if (job.output && !job.output.endsWith("\n")) feed.write("\n");
            feed.write(job.ok ? `${DIM}✓ done${RESET}\n\n` : `${RED}✗ it didn't work${RESET}\n\n`);
            setLast({ cmd, done: true, ok: job.ok });
            await refreshAll();
            // Fine: tuck the terminal away after a moment. Failures stay in view.
            if (job.ok) later(() => { if (!running.current && !pinned.current) setOpen(false); }, 4000);
            return resolve(job);
          }
        } catch { /* try again */ }
        later(tick, 200);
      };
      tick();
    });
  }, [feed]);

  useEffect(() => {
    const t = timers.current;
    const key = (e: KeyboardEvent) => {
      if (e.defaultPrevented || document.querySelector('[role="dialog"], [role="menu"], [role="listbox"]')) return;
      if (e.key === "`" && !(e.target as HTMLElement).closest("input, textarea, .cm-editor") && used) {
        e.preventDefault();
        pinned.current = !open;
        setOpen((o) => !o);
      }
    };
    addEventListener("keydown", key);
    return () => { removeEventListener("keydown", key); t.forEach((x) => clearTimeout(x)); };
  }, [open, used]);

  // Load the terminal ahead of time, so the first command shows at once.
  useEffect(() => {
    const idle = window.requestIdleCallback ?? ((f: () => void) => setTimeout(f, 500));
    idle(preloadTerminal);
  }, []);

  return (
    <RunContext.Provider value={run}>
      {children}
      {used && (
        <div data-console className="pointer-events-none fixed inset-x-0 bottom-0 z-50 flex justify-center px-4 pb-4">
          <div
            inert={!open}
            onPointerDown={() => { pinned.current = true; }}
            className={cn(
              "w-full max-w-[960px] overflow-hidden rounded-2xl bg-term shadow-[0_8px_40px_-8px_rgb(0_0_0/0.5)] ring-1 ring-white/10 transition-[transform,opacity] duration-300 ease-[cubic-bezier(0.16,1,0.3,1)]",
              open ? "pointer-events-auto translate-y-0 opacity-100" : "translate-y-6 opacity-0",
            )}
          >
            <div className="flex h-9 items-center gap-2 border-b border-white/5 px-3.5 font-mono text-[11.5px] text-zinc-400">
              <SquareTerminal className="size-3.5 text-zinc-500" />
              {last && (
                <>
                  <span className="truncate text-zinc-200">{last.cmd}</span>
                  {!last.done && <span className="size-1.5 animate-pulse rounded-full bg-primary" />}
                  {last.done && (last.ok ? <Check className="size-3.5 text-success" /> : <X className="size-3.5 text-danger" />)}
                </>
              )}
              <span className="ml-auto flex items-center gap-0.5">
                <button className="rounded-md p-1 text-zinc-500 hover:bg-white/10 hover:text-zinc-200" title="clear" onClick={() => feed.clear()}>
                  <Eraser className="size-3.5" />
                </button>
                <button className="rounded-md p-1 text-zinc-500 hover:bg-white/10 hover:text-zinc-200" title="hide ( ` )" onClick={() => { pinned.current = false; setOpen(false); }}>
                  <ChevronDown className="size-3.5" />
                </button>
              </span>
            </div>
            <div className="h-[min(220px,40dvh)] px-3 py-2">
              <Suspense fallback={null}>
                <Xterm feed={feed} />
              </Suspense>
            </div>
          </div>
        </div>
      )}
      {used && (
        <button
          onClick={() => { pinned.current = true; setOpen(true); }}
          className={cn(
            "fixed right-5 bottom-5 z-40 flex h-9 items-center gap-1.5 rounded-full bg-term px-3.5 font-mono text-[11.5px] text-zinc-300 shadow-lg ring-1 ring-white/10 transition-[transform,opacity] duration-300 hover:text-white",
            open ? "pointer-events-none translate-y-2 opacity-0" : "opacity-100",
          )}
          title="show the terminal ( ` )"
        >
          <SquareTerminal className="size-3.5" />terminal
          {last && last.done && !last.ok && <span className="size-1.5 rounded-full bg-danger" />}
        </button>
      )}
    </RunContext.Provider>
  );
}
