import { StreamLanguage, type StringStream } from "@codemirror/language";
import { tags as t } from "@lezer/highlight";

type State = { lhs: boolean; depth: number; expectKey: boolean };

/** TOML as gw writes it: tables, keys (also inside `{ }`), strings, `secret:` references. */
export const toml = StreamLanguage.define<State>({
  name: "toml",
  startState: () => ({ lhs: true, depth: 0, expectKey: false }),
  token(stream: StringStream, state: State) {
    if (stream.sol() && state.depth === 0) state.lhs = true;
    if (stream.eatSpace()) return null;
    const ch = stream.peek()!;
    if (ch === "#") { stream.skipToEnd(); return "comment"; }
    if (state.lhs && state.depth === 0 && ch === "[") {
      stream.match(/^\[\[?[^\]]*\]?\]?/);
      return "heading";
    }
    if (ch === '"' || ch === "'") {
      const quote = stream.next()!;
      const start = stream.pos;
      let escaped = false;
      while (!stream.eol()) {
        const c = stream.next();
        if (c === quote && !escaped) break;
        escaped = c === "\\" && !escaped;
      }
      const body = stream.string.slice(start, stream.pos);
      if (state.lhs || state.expectKey) return "propertyName";
      return body.startsWith("secret:") ? "special" : "string";
    }
    if ((state.lhs || state.expectKey) && stream.match(/^[\w.-]+/)) return "propertyName";
    if (ch === "=") { stream.next(); state.lhs = false; state.expectKey = false; return "operator"; }
    if (ch === "{") { stream.next(); state.depth++; state.expectKey = true; return "brace"; }
    if (ch === "}") { stream.next(); state.depth = Math.max(0, state.depth - 1); return "brace"; }
    if (ch === ",") { stream.next(); if (state.depth > 0) state.expectKey = true; return "separator"; }
    if (ch === "[" || ch === "]") { stream.next(); return "squareBracket"; }
    if (stream.match(/^(true|false)\b/)) return "bool";
    if (stream.match(/^[+-]?\d[\d_]*(\.\d+)?/)) return "number";
    stream.next();
    return null;
  },
  languageData: { commentTokens: { line: "#" } },
  tokenTable: {
    heading: t.heading,
    propertyName: t.propertyName,
    special: t.special(t.string),
    bool: t.bool,
    brace: t.brace,
    separator: t.separator,
    squareBracket: t.squareBracket,
    operator: t.operator,
  },
});
