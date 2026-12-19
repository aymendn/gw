import { Select as S } from "radix-ui";
import { Check, ChevronDown } from "lucide-react";
import { cn } from "@/lib/utils";

type Props = {
  label: string;
  value: string;
  options: [string, string][];
  onChange: (value: string) => void;
  className?: string;
  required?: boolean;
};

export function Select({ label, value, options, onChange, className, required }: Props) {
  return (
    <S.Root required={required} value={value ? "v:" + value : required ? "" : "empty"} onValueChange={v => onChange(v === "empty" ? "" : v.slice(2))}>
      <S.Trigger aria-label={label} className={cn("field flex min-w-0 items-center justify-between gap-2.5 text-foreground data-[state=open]:border-default-300 data-[state=open]:bg-content1 data-[state=open]:shadow-raised [&>span]:truncate", className)}>
        <S.Value placeholder="Choose…" />
        <S.Icon asChild><ChevronDown className="size-4 shrink-0 text-default-500" /></S.Icon>
      </S.Trigger>
      <S.Portal>
        <S.Content position="popper" sideOffset={5} collisionPadding={10} className="popup min-w-[var(--radix-select-trigger-width)] max-h-[var(--radix-select-content-available-height)]">
          <S.Viewport>
            {options.filter(([key]) => !required || key).map(([key, text]) => (
              <S.Item className="menu-item" key={key} value={key ? "v:" + key : "empty"}>
                <S.ItemText>{text}</S.ItemText>
                <S.ItemIndicator className="ml-auto"><Check className="size-4" /></S.ItemIndicator>
              </S.Item>
            ))}
          </S.Viewport>
        </S.Content>
      </S.Portal>
    </S.Root>
  );
}
