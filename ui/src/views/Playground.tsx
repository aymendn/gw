import { useState } from "react";
import { post, type Tool } from "@/api";
import { Input } from "@/components/ui/input";
import { Button } from "@/components/ui/button";

type Result = { ok: boolean; ms: number; chars: number; approx_tokens: number; output: string; error?: string };
type Property = { type?: string; description?: string; enum?: unknown[] };
function pretty(value: string) {
  try {
    return JSON.stringify(JSON.parse(value), null, 2);
  } catch {
    return value;
  }
}

export default function Playground({ id, tool }: { id: string; tool: Tool }) {
  const props = tool.input_schema?.properties;
  const fields = props && typeof props === "object" ? Object.entries(props as Record<string, Property>) : [];
  const simple =
    fields.length > 0 &&
    fields.every(([, p]) => p && ["string", "number", "integer", "boolean"].includes(p.type ?? ""));
  const required = tool.input_schema?.required;
  const [raw, toggle] = useState(!simple),
    [json, edit] = useState("{}"),
    [values, set] = useState<Record<string, string>>({});
  const [result, show] = useState<Result>(),
    [error, fail] = useState(""),
    [busy, wait] = useState(false);
  const formArgs = () =>
    Object.fromEntries(
      fields
        .filter(([k]) => values[k] !== undefined && values[k] !== "")
        .map(([k, p]) => [
          k,
          p.type === "string" ? values[k] : p.type === "boolean" ? values[k] === "true" : Number(values[k]),
        ]),
    );
  return (
    <form
      className="space-y-3 bg-content1 p-4"
      onSubmit={async (e) => {
        e.preventDefault();
        fail("");
        show(undefined);
        wait(true);
        try {
          const args = raw ? JSON.parse(json) : formArgs();
          if (!args || typeof args !== "object" || Array.isArray(args))
            throw Error("Arguments must be a JSON object.");
          show(await post<Result>("/try", { id, tool: tool.name, args }));
        } catch (e) {
          fail((e as Error).message);
        } finally {
          wait(false);
        }
      }}
    >
      <div className="line justify-between">
        <strong>Playground</strong>
        {simple && (
          <Button
            type="button"
            variant="light"
            onClick={() => {
              if (!raw) edit(JSON.stringify(formArgs(), null, 2));
              toggle(!raw);
            }}
          >
            {raw ? "Form" : "JSON"}
          </Button>
        )}
      </div>
      <p className="muted">{tool.about}</p>
      {raw ? (
        <textarea
          aria-label="JSON arguments"
          className="min-h-28 w-full rounded-xl bg-default-100 p-3 font-mono text-sm"
          value={json}
          onChange={(e) => edit(e.target.value)}
        />
      ) : (
        fields.map(([k, p]) => {
          const must = Array.isArray(required) && required.includes(k);
          const options = p.enum ?? (p.type === "boolean" ? [true, false] : null);
          const change = (v: string) => set({ ...values, [k]: v });
          return (
            <label className="block text-sm" key={k}>
              {k}
              {must ? " *" : ""}
              {options ? (
                <select
                  className="block w-full"
                  required={must}
                  value={values[k] ?? ""}
                  onChange={(e) => change(e.target.value)}
                >
                  <option value="">Choose…</option>
                  {options.map((v) => (
                    <option key={String(v)}>{String(v)}</option>
                  ))}
                </select>
              ) : (
                <Input
                  required={must}
                  type={p.type === "string" ? "text" : "number"}
                  step={p.type === "integer" ? 1 : "any"}
                  value={values[k] ?? ""}
                  onChange={(e) => change(e.target.value)}
                />
              )}
              <span className="muted">{p.description}</span>
            </label>
          );
        })
      )}
      <div className="line">
        {tool.write && <span className="text-warning-ink">This runs a live write and can change data.</span>}
        <Button className="ml-auto" disabled={busy} variant="solid">
          {busy ? "Running…" : "Run tool"}
        </Button>
      </div>
      {error && (
        <p role="alert" className="text-danger-ink">
          {error}
        </p>
      )}
      {result && (
        <>
          <div className="muted">
            {result.ok ? "Success" : "Failed"} · {result.ms} ms · ~{result.approx_tokens} tokens · {result.chars}{" "}
            characters
          </div>
          <pre className="max-h-72 overflow-auto rounded-xl bg-default-100 p-3 text-xs">
            {result.error || pretty(result.output)}
          </pre>
        </>
      )}
    </form>
  );
}
