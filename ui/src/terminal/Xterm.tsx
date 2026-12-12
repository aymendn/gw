import { useEffect, useRef } from "react";
import { Terminal } from "@xterm/xterm";
import { FitAddon } from "@xterm/addon-fit";
import { WebLinksAddon } from "@xterm/addon-web-links";
import "@xterm/xterm/css/xterm.css";

export type Feed = { past: () => string; subscribe: (write: (chunk: string) => void) => () => void };

/** A real terminal (xterm.js, as in VS Code) showing what gw prints. */
export default function Xterm({ feed }: { feed: Feed }) {
  const host = useRef<HTMLDivElement>(null);

  useEffect(() => {
    const term = new Terminal({
      convertEol: true,
      disableStdin: true,
      cursorBlink: false,
      cursorInactiveStyle: "none",
      fontFamily: '"Geist Mono Variable", ui-monospace, "SF Mono", monospace',
      fontSize: 12,
      lineHeight: 1.45,
      scrollback: 5000,
      allowTransparency: true,
      theme: {
        background: "#0b0b0d",
        foreground: "#d4d4d8",
        cursor: "#0b0b0d",
        selectionBackground: "#006fee66",
        black: "#18181b", brightBlack: "#52525b",
        red: "#f31260", brightRed: "#f54180",
        green: "#17c964", brightGreen: "#45d483",
        yellow: "#f5a524", brightYellow: "#f7b750",
        blue: "#338ef7", brightBlue: "#66aaf9",
        magenta: "#9353d3", brightMagenta: "#ae7ede",
        cyan: "#06b7db", brightCyan: "#3ec1dc",
        white: "#d4d4d8", brightWhite: "#ffffff",
      },
    });
    const fit = new FitAddon();
    term.loadAddon(fit);
    // Sign-in links open in a new tab when clicked.
    term.loadAddon(new WebLinksAddon((_, url) => window.open(url, "_blank", "noopener")));
    term.open(host.current!);
    fit.fit();
    term.write("\x1b[?25l" + feed.past());
    const unsubscribe = feed.subscribe((chunk) => term.write(chunk));
    const resize = new ResizeObserver(() => fit.fit());
    resize.observe(host.current!);
    return () => { unsubscribe(); resize.disconnect(); term.dispose(); };
  }, [feed]);

  return <div ref={host} className="h-full w-full" />;
}
