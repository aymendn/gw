import type { ReactNode } from "react";
import { Dialog as D } from "radix-ui";
import { X } from "lucide-react";
import { cn } from "@/lib/utils";

/** A centered card over a dimmed page. Closes on Esc, outside click or the ×. */
export function Dialog({
  open, onClose, title, children, className, wide,
}: { open: boolean; onClose: () => void; title: string; children: ReactNode; className?: string; wide?: boolean }) {
  return (
    <D.Root open={open} onOpenChange={(o) => !o && onClose()}>
      <D.Portal>
        <D.Overlay className="fixed inset-0 z-40 grid grid-cols-[minmax(0,1fr)] place-items-start justify-items-center overflow-x-hidden overflow-y-auto bg-black/35 px-4 pt-[9vh] pb-10  data-[state=closed]:animate-overlay-out data-[state=open]:animate-overlay-in dark:bg-black/60">
          <D.Content
            aria-describedby={undefined}
            // Fields that want focus take it themselves; otherwise nothing lights up.
            onOpenAutoFocus={(e) => e.preventDefault()}
            // The command console below stays usable while a dialog is open.
            onPointerDownOutside={(e) => (e.target as HTMLElement).closest("[data-console]") && e.preventDefault()}
            onInteractOutside={(e) => (e.target as HTMLElement).closest("[data-console]") && e.preventDefault()}
            className={cn(
              "relative min-w-0 w-full rounded-[18px] border border-divider bg-content1 shadow-dialog outline-none data-[state=closed]:animate-dialog-out data-[state=open]:animate-dialog-in",
              wide ? "max-w-[720px]" : "max-w-[520px]",
              className,
            )}
          >
            <D.Title className="sr-only">{title}</D.Title>
            {children}
            <D.Close className="absolute top-3.5 right-3.5 grid size-7 place-items-center rounded-full text-default-500 transition-colors hover:bg-default-100 hover:text-foreground" aria-label="close">
              <X className="size-4" />
            </D.Close>
          </D.Content>
        </D.Overlay>
      </D.Portal>
    </D.Root>
  );
}
