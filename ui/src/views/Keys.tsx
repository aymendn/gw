import { useState } from "react";
import { KeyRound, Plus, Trash2 } from "lucide-react";
import { useApi } from "@/api";
import { useRun } from "@/run";
import { ConfirmDialog, NameDialog } from "@/components/ui/dialog";
import { Button } from "@/components/ui/button";
import { Empty, Label, Skeleton } from "@/components/ui/section";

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
      <Label text="Stored keys" count={data?.length}>
        <Button variant="bordered" onClick={() => setNaming("")}>
          <Plus className="size-3.5" />
          Add key
        </Button>
      </Label>
      <NameDialog
        open={naming !== null}
        title="Add a key"
        action="Continue"
        placeholder="openai_key"
        value={naming ?? ""}
        onChange={(value) => setNaming(value.replace(/[^\w.-]/g, ""))}
        onClose={() => setNaming(null)}
        onSubmit={add}
      >
        Enter the key name here. A separate gw window will ask for the secret value.
      </NameDialog>

      {!data ? (
        <Skeleton rows={3} />
      ) : data.length === 0 ? (
        <Empty>No keys stored.</Empty>
      ) : (
        <div className="settings-list">
          {data.map((name) => (
            <div key={name} className="flex items-center gap-3">
              <KeyRound className="size-3.5 text-default-400" />
              <span className="min-w-0 truncate font-mono text-[12.5px]" title={name}>
                {name}
              </span>
              <span className="hidden font-mono text-[12px] tracking-widest text-default-300 sm:inline">••••••••</span>
              <div className="ml-auto flex items-center gap-1.5">
                <Button variant="bordered" size="sm" onClick={() => run(["secret", "set", name])}>
                  Replace
                </Button>
                <Button variant="light" size="icon" aria-label={"Delete " + name} onClick={() => setConfirm(name)}>
                  <Trash2 className="size-4" />
                </Button>
              </div>
            </div>
          ))}
        </div>
      )}

      <ConfirmDialog
        open={confirm !== null}
        onClose={() => setConfirm(null)}
        title="Delete key?"
        action="Delete key"
        onConfirm={() => {
          if (confirm) run(["secret", "rm", confirm]);
        }}
      >
        Delete {confirm}? Apps using this key may stop working.
      </ConfirmDialog>
      <p className="mt-3 px-1 text-[12px] text-default-400">
        Values are typed into gw's own window, never into this page, and never shown here.
      </p>
    </section>
  );
}
