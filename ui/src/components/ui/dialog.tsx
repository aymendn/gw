import { useLayoutEffect, useRef, type ReactNode } from "react";
import { Dialog as D } from "radix-ui";
import { X } from "lucide-react";
import { cn } from "@/lib/utils";
import { Input } from "./input";
import { Button } from "./button";

type Props = {
  open: boolean;
  onClose: () => void;
  title: string;
  children: ReactNode;
  className?: string;
  wide?: boolean;
  returnFocus?: HTMLElement | null;
};

export function Dialog({ open, onClose, title, children, className, wide, returnFocus }: Props) {
  const previous = useRef<HTMLElement | null>(null);
  useLayoutEffect(() => {
    if (open && document.activeElement instanceof HTMLElement) previous.current = document.activeElement;
  }, [open]);
  return (
    <D.Root open={open} onOpenChange={(o) => !o && onClose()}>
      <D.Portal>
        <D.Overlay className="fixed inset-0 z-50 grid place-items-center bg-black/30 p-3 backdrop-blur-[2px] dark:bg-black/55 data-[state=open]:animate-overlay-in data-[state=closed]:animate-overlay-out">
          <D.Content
            aria-describedby={undefined}
            onOpenAutoFocus={(e) => {
              const panel = e.currentTarget as HTMLElement;
              e.preventDefault();
              (panel.querySelector<HTMLElement>("[data-initial-focus]") ?? panel).focus({ preventScroll: true });
            }}
            onCloseAutoFocus={(e) => {
              e.preventDefault();
              const target = previous.current;
              (target?.isConnected && target !== document.body ? target : returnFocus)?.focus({ preventScroll: true });
            }}
            onInteractOutside={(e) => (e.target as HTMLElement).closest("[data-console]") && e.preventDefault()}
            className={cn(
              "relative min-w-0 w-full max-h-[calc(100dvh-2rem)] overflow-hidden rounded-[22px] bg-content1 shadow-dialog outline-none data-[state=closed]:animate-dialog-out data-[state=open]:animate-dialog-in",
              wide ? "max-w-[600px]" : "max-w-[460px]",
              className,
            )}
          >
            <D.Title className="sr-only">{title}</D.Title>
            <div className="max-h-[inherit] overflow-y-auto overscroll-contain">{children}</div>
            <D.Close
              className="absolute top-3.5 right-3.5 grid size-8 place-items-center rounded-full bg-content1 text-default-400 hover:bg-default-100 hover:text-foreground"
              aria-label="Close"
            >
              <X className="size-4" />
            </D.Close>
          </D.Content>
        </D.Overlay>
      </D.Portal>
    </D.Root>
  );
}

export function ConfirmDialog({
  open,
  onClose,
  title,
  children,
  action,
  onConfirm,
  returnFocus,
}: Props & {
  action: string;
  onConfirm: () => void;
}) {
  return (
    <Dialog open={open} onClose={onClose} title={title} returnFocus={returnFocus}>
      <div className="p-6">
        <h2 className="pr-9">{title}</h2>
        <div className="muted mt-2.5 break-words">{children}</div>
        <div className="mt-6 flex flex-wrap justify-end gap-2">
          <Button data-initial-focus variant="bordered" size="md" onClick={onClose}>
            Cancel
          </Button>
          <Button
            variant="danger"
            size="md"
            onClick={() => {
              onClose();
              onConfirm();
            }}
          >
            {action}
          </Button>
        </div>
      </div>
    </Dialog>
  );
}

export function NameDialog({
  open,
  title,
  children,
  action,
  placeholder,
  value,
  onChange,
  onClose,
  onSubmit,
}: Props & {
  action: string;
  placeholder: string;
  value: string;
  onChange: (value: string) => void;
  onSubmit: (value: string) => void;
}) {
  return (
    <Dialog open={open} onClose={onClose} title={title}>
      <form
        className="space-y-4 p-6"
        onSubmit={(event) => {
          event.preventDefault();
          if (value.trim()) onSubmit(value);
        }}
      >
        <h2 className="pr-9">{title}</h2>
        <label className="block text-sm">
          Name
          <Input
            data-initial-focus
            required
            value={value}
            placeholder={placeholder}
            onChange={(e) => onChange(e.target.value)}
          />
        </label>
        <p className="muted">{children}</p>
        <div className="flex justify-end gap-2">
          <Button type="button" variant="bordered" size="md" onClick={onClose}>
            Cancel
          </Button>
          <Button type="submit" variant="solid" size="md" disabled={!value.trim()}>
            {action}
          </Button>
        </div>
      </form>
    </Dialog>
  );
}
