import { useEffect, useRef } from "react";
import { EditorState } from "@codemirror/state";
import { EditorView, drawSelection, highlightActiveLine, keymap, lineNumbers, placeholder as hint } from "@codemirror/view";
import { defaultKeymap, history, historyKeymap, indentWithTab } from "@codemirror/commands";
import { HighlightStyle, Language, defineLanguageFacet, syntaxHighlighting, indentUnit } from "@codemirror/language";
import { parser as markdownParser, GFM } from "@lezer/markdown";
import { yamlFrontmatter } from "@codemirror/lang-yaml";
import { autocompletion, closeBrackets, closeBracketsKeymap, completionKeymap, startCompletion } from "@codemirror/autocomplete";
import { searchKeymap, highlightSelectionMatches } from "@codemirror/search";
import { tags as t } from "@lezer/highlight";
import { toml } from "./toml";
import { tomlCompletions, type Known } from "./complete";

export type { Known };

// Markdown without the HTML/CSS/JS languages `@codemirror/lang-markdown` brings along.
const facet = defineLanguageFacet({ commentTokens: { block: { open: "<!--", close: "-->" } } });
const markdown = new Language(facet, markdownParser.configure([GFM, { props: [] }]), [], "markdown");

// Colors come from CSS variables, so light and dark both work.
const colors = HighlightStyle.define([
  { tag: t.heading1, color: "var(--syn-heading)", fontWeight: "700" },
  { tag: [t.heading2, t.heading3, t.heading4, t.heading5, t.heading6], color: "var(--syn-heading)", fontWeight: "600" },
  { tag: t.heading, color: "var(--syn-heading)", fontWeight: "600" },
  { tag: t.strong, fontWeight: "700", color: "var(--syn-strong)" },
  { tag: t.emphasis, fontStyle: "italic", color: "var(--syn-strong)" },
  { tag: t.strikethrough, textDecoration: "line-through" },
  { tag: t.monospace, color: "var(--syn-code)" },
  { tag: [t.link, t.url], color: "var(--syn-link)" },
  { tag: t.url, textDecoration: "underline", textUnderlineOffset: "2px" },
  { tag: t.quote, color: "var(--syn-quote)", fontStyle: "italic" },
  { tag: [t.processingInstruction, t.contentSeparator, t.meta], color: "var(--syn-mark)" },
  { tag: t.propertyName, color: "var(--syn-key)" },
  { tag: t.string, color: "var(--syn-string)" },
  { tag: t.special(t.string), color: "var(--syn-secret)" },
  { tag: [t.number, t.bool, t.atom], color: "var(--syn-number)" },
  { tag: t.comment, color: "var(--syn-comment)", fontStyle: "italic" },
  { tag: [t.brace, t.squareBracket, t.separator, t.operator], color: "var(--syn-mark)" },
]);

const MONO = '"Geist Mono Variable", ui-monospace, "SF Mono", monospace';
const SANS = '"Geist Variable", ui-sans-serif, system-ui, sans-serif';

const theme = EditorView.theme({
  "&": { height: "100%", fontSize: "12.5px", backgroundColor: "transparent", color: "var(--foreground)" },
  "&.cm-focused": { outline: "none" },
  ".cm-scroller": { fontFamily: MONO, lineHeight: "1.7", overflow: "auto" },
  ".cm-content": { padding: "16px 0", caretColor: "var(--primary)" },
  ".cm-line": { padding: "0 20px" },
  ".cm-cursor": { borderLeft: "2px solid var(--primary)" },
  ".cm-activeLine": { backgroundColor: "var(--syn-line)" },
  "&.cm-focused .cm-selectionBackground, .cm-selectionBackground, ::selection": { backgroundColor: "var(--syn-selection) !important" },
  ".cm-selectionMatch": { backgroundColor: "var(--syn-line)" },
  ".cm-gutters": { backgroundColor: "transparent", border: "none", color: "var(--default-400)" },
  ".cm-lineNumbers .cm-gutterElement": { padding: "0 4px 0 16px", minWidth: "32px", fontSize: "11px" },
  ".cm-activeLineGutter": { backgroundColor: "transparent", color: "var(--foreground)" },
  ".cm-placeholder": { color: "var(--default-400)", fontStyle: "normal" },
  ".cm-tooltip": { border: "none", backgroundColor: "var(--content1)", borderRadius: "12px", boxShadow: "0 0 0 1px var(--divider), 0 16px 40px -12px rgb(0 0 0 / 0.35)", overflow: "hidden" },
  ".cm-tooltip-autocomplete > ul": { fontFamily: MONO, fontSize: "12px", padding: "4px", maxHeight: "260px" },
  ".cm-tooltip-autocomplete > ul > li": { padding: "3px 8px !important", borderRadius: "8px", lineHeight: "1.6" },
  ".cm-tooltip-autocomplete > ul > li[aria-selected]": { backgroundColor: "var(--primary)", color: "white" },
  ".cm-completionDetail": { fontFamily: SANS, fontStyle: "normal", marginLeft: "12px", opacity: "0.6" },
  ".cm-completionIcon": { display: "none" },
  ".cm-panels": { backgroundColor: "var(--default-100)", color: "var(--foreground)", borderColor: "var(--divider)" },
});

type Props = {
  value: string;
  language: "markdown" | "toml";
  onChange: (text: string) => void;
  onBlur?: () => void;
  onSave?: () => void;
  placeholder?: string;
  known?: () => Known;
};

/** Plain text that's colored as you type, like VS Code. Nothing is rendered. */
export default function CodeEditor({ value, language, onChange, onBlur, onSave, placeholder, known }: Props) {
  const host = useRef<HTMLDivElement>(null);
  // Latest callbacks, without rebuilding the editor.
  const latest = useRef({ onChange, onBlur, onSave, known });
  latest.current = { onChange, onBlur, onSave, known };

  useEffect(() => {
    const lang = language === "markdown"
      ? [yamlFrontmatter({ content: markdown }), EditorView.lineWrapping]
      : [
          toml,
          lineNumbers(),
          closeBrackets(),
          autocompletion({ override: [tomlCompletions(() => latest.current.known?.() ?? { servers: [], keys: [] })], icons: false }),
          // `secret:` and `[` aren't word characters, so open the list for them by hand.
          EditorView.updateListener.of((u) => {
            if (!u.docChanged || !u.transactions.some((tr) => tr.isUserEvent("input.type"))) return;
            const pos = u.state.selection.main.head;
            const before = u.state.sliceDoc(Math.max(0, pos - 8), pos);
            if (before.endsWith("secret:") || /^\s*\[$/.test(u.state.doc.lineAt(pos).text.slice(0, pos - u.state.doc.lineAt(pos).from))) {
              queueMicrotask(() => startCompletion(u.view));
            }
          }),
        ];
    const view = new EditorView({
      parent: host.current!,
      state: EditorState.create({
        doc: value,
        extensions: [
          history(),
          drawSelection(),
          highlightActiveLine(),
          highlightSelectionMatches(),
          indentUnit.of("  "),
          syntaxHighlighting(colors),
          theme,
          ...lang,
          placeholder ? hint(placeholder) : [],
          keymap.of([
            { key: "Mod-s", preventDefault: true, run: () => { latest.current.onSave?.(); return true; } },
            ...closeBracketsKeymap,
            ...completionKeymap,
            ...searchKeymap,
            ...historyKeymap,
            ...defaultKeymap,
            indentWithTab,
          ]),
          EditorView.updateListener.of((u) => u.docChanged && latest.current.onChange(u.state.doc.toString())),
          EditorView.domEventHandlers({ blur: () => { latest.current.onBlur?.(); } }),
        ],
      }),
    });
    return () => view.destroy();
    // The editor owns the text once it exists; remount with a new `key` to reload it.
  }, [language]); // eslint-disable-line react-hooks/exhaustive-deps

  return <div ref={host} className="min-h-0 flex-1" />;
}
