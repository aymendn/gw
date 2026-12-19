import { AnimatePresence, motion } from "motion/react";
import { useEffect, useState, type ReactNode } from "react";
import { cn } from "@/lib/utils";

function useMediaQuery(query: string) {
  const [matches, setMatches] = useState(() => (typeof window !== "undefined" ? matchMedia(query).matches : true));
  useEffect(() => {
    const mql = matchMedia(query);
    setMatches(mql.matches);
    const onChange = (e: MediaQueryListEvent) => setMatches(e.matches);
    mql.addEventListener("change", onChange);
    return () => mql.removeEventListener("change", onChange);
  }, [query]);
  return matches;
}

const FLUID_EASE = [0.32, 0.72, 0, 1] as const;

/**
 * Master-detail split workspace:
 * - Closed: master list sits centered inside a rounded elevated card.
 * - Open on desktop (>= 1024px): master list smoothly glides to the left column
 *   while the detail panel expands smoothly on the right.
 * - Open on tablet/mobile (< 1024px): detail panel slides in over the list with a
 *   clear backdrop and back/close affordance.
 */
export function SplitWorkspace({
  open,
  detailKey,
  onClose,
  master,
  detail,
  detailLabel = "Details",
}: {
  open: boolean;
  detailKey: string | null;
  onClose: () => void;
  master: (compact: boolean) => ReactNode;
  detail: ReactNode;
  detailLabel?: string;
}) {
  const isDesktop = useMediaQuery("(min-width: 1024px)");
  const isWide = useMediaQuery("(min-width: 1280px)");
  const compact = open && isDesktop;
  const targetWidth = isWide ? "66%" : "62%";

  return (
    <div className="relative flex h-full min-h-0 w-full min-w-0 overflow-hidden">
      {/* Master list pane — stays mounted so scroll position & filters are preserved */}
      <section
        id="main"
        className={cn(
          "relative min-h-0 min-w-0 flex-1 overflow-x-hidden overflow-y-auto overscroll-contain rounded-2xl bg-background shadow-panel transition-[padding] duration-300 ease-fluid",
        )}
      >
        <div
          className={cn(
            "mx-auto w-full transition-[max-width,padding] duration-300 ease-fluid",
            compact
              ? "max-w-none px-4 pt-5 pb-8"
              : "max-w-[900px] px-5 pt-7 pb-12 sm:px-8 md:px-10 md:pt-9",
          )}
        >
          {master(compact)}
        </div>
      </section>

      {/* Desktop side-by-side animated detail panel */}
      {isDesktop ? (
        <AnimatePresence initial={false}>
          {open && (
            <motion.aside
              key="split-detail-desktop"
              aria-label={detailLabel}
              initial={{ width: 0, marginLeft: 0, opacity: 0 }}
              animate={{ width: targetWidth, marginLeft: 12, opacity: 1 }}
              exit={{ width: 0, marginLeft: 0, opacity: 0 }}
              transition={{ duration: 0.36, ease: FLUID_EASE }}
              className="flex h-full min-h-0 shrink-0 overflow-hidden rounded-2xl bg-background shadow-panel"
            >
              <motion.div
                key={detailKey ?? "detail"}
                initial={{ opacity: 0, x: 14 }}
                animate={{ opacity: 1, x: 0 }}
                transition={{ duration: 0.24, ease: FLUID_EASE }}
                className="flex h-full min-h-0 w-full min-w-[540px] flex-col"
              >
                {detail}
              </motion.div>
            </motion.aside>
          )}
        </AnimatePresence>
      ) : (
        /* Tablet & mobile slide-over detail sheet */
        <AnimatePresence>
          {open && (
            <div className="fixed inset-0 z-40 flex justify-end">
              <motion.button
                type="button"
                aria-label="Close panel"
                onClick={onClose}
                initial={{ opacity: 0 }}
                animate={{ opacity: 1 }}
                exit={{ opacity: 0 }}
                transition={{ duration: 0.2 }}
                className="absolute inset-0 bg-black/30 backdrop-blur-[1.5px] dark:bg-black/55"
              />
              <motion.aside
                key="split-detail-mobile"
                aria-label={detailLabel}
                initial={{ x: "100%" }}
                animate={{ x: 0 }}
                exit={{ x: "100%" }}
                transition={{ duration: 0.32, ease: FLUID_EASE }}
                className="relative z-10 flex h-full w-full max-w-[740px] flex-col overflow-hidden bg-background shadow-dialog sm:m-2.5 sm:h-[calc(100%-1.25rem)] sm:rounded-2xl"
              >
                <motion.div
                  key={detailKey ?? "detail"}
                  initial={{ opacity: 0, y: 6 }}
                  animate={{ opacity: 1, y: 0 }}
                  transition={{ duration: 0.18, ease: FLUID_EASE }}
                  className="flex h-full min-h-0 w-full flex-col"
                >
                  {detail}
                </motion.div>
              </motion.aside>
            </div>
          )}
        </AnimatePresence>
      )}
    </div>
  );
}
