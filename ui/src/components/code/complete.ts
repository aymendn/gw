import type { Completion, CompletionContext, CompletionResult } from "@codemirror/autocomplete";

/** What the config editor can suggest, beyond gw's own settings. */
export type Known = { servers: string[]; keys: string[] };

const opt = (label: string, detail: string, type = "property"): Completion => ({ label, detail, type, apply: `${label} = ` });

const TOP = [
  opt("idle_minutes", "stop an app after this long unused"),
  opt("exit_minutes", "stop gw after this long with no agents"),
  opt("confirm", '"dialog", "deny" or "off"'),
  opt("use_when", '"asked" (you say gw) or "relevant" (whenever it fits)'),
  opt("path", "extra folders to find commands in"),
];

const SERVER = [
  opt("url", "a remote server's address"),
  opt("command", "a local server's program"),
  opt("args", "its arguments"),
  opt("env", "environment, values can be secret:name"),
  opt("files", "files written before it starts"),
  opt("bearer", "a token instead of browser sign-in"),
  opt("headers", "extra HTTP headers"),
  opt("oauth", "sign-in with your own app key"),
  opt("alias", "what you call this account, like work"),
  opt("default", "the account used when none is named"),
  opt("enabled", "false hides it from agents"),
  opt("allow", "tools that run without asking"),
  opt("confirm", "tools that always ask"),
  opt("deny", "tools that never run"),
  opt("skill", "which notes file to use"),
  opt("auth", "its own sign-in command"),
  opt("start_timeout_secs", "how long it may take to start"),
  opt("call_timeout_secs", "how long one call may take"),
];

const OAUTH = [opt("client", "secret:name holding the app key"), opt("scopes", "permissions to ask for"), opt("port", "fixed redirect port")];
const AUTH = [opt("command", "program to run"), opt("args", "its arguments"), opt("tool", "or call this tool"), opt("tool_args", "with these arguments")];

/** The `[table]` the cursor is in. */
function tableAt(context: CompletionContext): string {
  const doc = context.state.doc;
  for (let n = doc.lineAt(context.pos).number; n >= 1; n--) {
    const m = doc.line(n).text.match(/^\s*\[+\s*([^\]]+?)\s*\]/);
    if (m) return m[1];
  }
  return "";
}

export function tomlCompletions(known: () => Known) {
  return (context: CompletionContext): CompletionResult | null => {
    const line = context.state.doc.lineAt(context.pos);
    const before = line.text.slice(0, context.pos - line.from);
    const { servers, keys } = known();

    // Inside a string: secret names after `secret:`.
    const secret = before.match(/"secret:([\w.-]*)$/);
    if (secret) {
      return {
        from: context.pos - secret[1].length,
        options: keys.map((k) => ({ label: k, type: "variable", detail: "stored key" })),
        validFor: /^[\w.-]*$/,
      };
    }
    const quoteOpen = (before.match(/"/g)?.length ?? 0) % 2 === 1;
    if (quoteOpen) {
      const word = before.match(/"([\w:.-]*)$/);
      if (word && "secret:".startsWith(word[1].slice(0, 7)) && word[1].length > 0) {
        return { from: context.pos - word[1].length, options: [{ label: "secret:", type: "keyword", detail: "a stored key", apply: "secret:" }] };
      }
      return null;
    }

    // `[servers.…]` headers.
    const header = before.match(/^\s*\[([\w.-]*)$/);
    if (header) {
      const options: Completion[] = [{ label: "servers.", type: "namespace", detail: "a new app" }];
      for (const s of servers) {
        options.push({ label: `servers.${s}`, type: "class" });
        for (const sub of ["env", "headers", "oauth", "files", "auth"]) options.push({ label: `servers.${s}.${sub}`, type: "class" });
      }
      return { from: context.pos - header[1].length, options, validFor: /^[\w.-]*$/ };
    }

    const table = tableAt(context);
    const eq = before.indexOf("=");
    // A value.
    if (eq >= 0) {
      const key = before.slice(0, eq).trim();
      const word = context.matchBefore(/[\w-]*$/);
      if (!word || (word.from === word.to && !context.explicit)) return null;
      const values: Record<string, Completion[]> = {
        confirm: table === "" ? ["dialog", "deny", "off"].map((v) => ({ label: `"${v}"`, type: "enum" })) : [],
        use_when: table === "" ? ["asked", "relevant"].map((v) => ({ label: `"${v}"`, type: "enum" })) : [],
        default: [{ label: "true", type: "keyword" }, { label: "false", type: "keyword" }],
        enabled: [{ label: "true", type: "keyword" }, { label: "false", type: "keyword" }],
      };
      const options = values[key] ?? [];
      return options.length ? { from: word.from, options } : null;
    }

    // A key.
    const word = context.matchBefore(/[\w-]*$/);
    if (!word || (word.from === word.to && !context.explicit)) return null;
    let options: Completion[] = [];
    if (table === "") options = TOP;
    else if (/^servers\.[\w-]+$/.test(table)) options = SERVER;
    else if (table.endsWith(".oauth")) options = OAUTH;
    else if (table.endsWith(".auth")) options = AUTH;
    else return null;
    return { from: word.from, options, validFor: /^[\w-]*$/ };
  };
}
