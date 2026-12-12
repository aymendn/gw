import { useState } from "react";
import { KeyRound, Plus, Trash2 } from "lucide-react";
import { useApi } from "@/api";
import { useRun } from "@/run";
import { cn } from "@/lib/utils";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Card, Empty, Label, Skeleton } from "@/components/ui/section";

export default function Keys() {
  const { data } = useApi<string[]>("/keys");
  const run = useRun();
  const [naming, setNaming] = useState<string | null>(null);
  const [confirm, setConfirm] = useState<string | null>(null);

  const add = (raw: string) => {
    const name = raw.trim();
    setNaming(null);
    if (name) run(["secret", "set", name]);
  };

  return (
    <section>
      <Label text="keys" count={data?.length}>
        <Button variant="light" size="icon" title="add a key" onClick={() => setNaming("")}><Plus /></Button>
      </Label>
      {naming !== null && (
        <Input
          autoFocus
          value={naming}
          onChange={(e) => setNaming(e.target.value.replace(/[^\w.-]/g, ""))}
          onKeyDown={(e) => {
            if (e.key === "Enter") add(naming);
            if (e.key === "Escape") setNaming(null);
          }}
          onBlur={() => setNaming(null)}
          placeholder="its name, like openai_key. A window then asks for the value."
          className="mb-3 font-mono text-[12px]"
        />
      )}
      <Card>
        {!data && <Skeleton rows={3} />}
        {data?.length === 0 && <Empty>No keys stored.</Empty>}
        {data?.map((name) => (
          <div key={name} className="group flex h-11 items-center gap-3 border-b border-divider px-4 last:border-b-0 ">
            <KeyRound className="size-3.5 text-default-400" />
            <span className="font-mono text-[12.5px]">{name}</span>
            <span className="font-mono text-[12px] tracking-widest text-default-300">••••••••</span>
            <div className={cn("ml-auto flex items-center gap-1", confirm !== name && "opacity-0 group-hover:opacity-100 focus-within:opacity-100")}>
              {confirm === name ? (
                <>
                  <span className="mr-1 font-mono text-[11px] text-danger-ink">delete {name}?</span>
                  <Button variant="light" onClick={() => setConfirm(null)}>keep</Button>
                  <Button variant="danger-flat" onClick={() => { setConfirm(null); run(["secret", "rm", name]); }}>delete</Button>
                </>
              ) : (
                <>
                  <Button variant="light" onClick={() => run(["secret", "set", name])}>replace</Button>
                  <Button variant="danger" size="icon" title="delete" onClick={() => setConfirm(name)}><Trash2 /></Button>
                </>
              )}
            </div>
          </div>
        ))}
      </Card>
      <p className="mt-3 px-1 text-[12px] text-default-400">
        Values are typed into gw's own window, never into this page, and never shown here.
      </p>
    </section>
  );
}
