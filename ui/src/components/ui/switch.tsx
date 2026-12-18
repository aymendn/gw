import { cn } from "@/lib/utils";


export function Switch({ label, on, onChange, disabled }: { label: string; on: boolean; onChange: (on: boolean) => void; disabled?: boolean }) {
  return (
    <button
      type="button"
      role="switch"
      aria-label={label}
      aria-checked={on}
      disabled={disabled}
      onClick={() => onChange(!on)}
      className={cn(
        "relative h-[21px] w-[34px] shrink-0 rounded-full transition-colors duration-200 disabled:opacity-40",
        on ? "bg-[#398342]" : "bg-default-200 dark:bg-default-300",
      )}
    >
      <span
        className={cn(
          "absolute top-[2px] left-[2px] size-[17px] rounded-full bg-white shadow-sm transition-transform duration-150 ease-out",
          on && "translate-x-[13px]",
        )}
      />
    </button>
  );
}
