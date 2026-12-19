import { useState } from "react";

// Bundled official, icon-only brand SVGs in /logos/<id>.svg (sourced from svgl.app,
// Iconify logos-icon, LobeHub icons, and official vendor assets).
const LOCAL_LOGOS = new Set([
  "airtable",
  "antigravity",
  "apify",
  "asana",
  "atlassian",
  "aws",
  "brave-search",
  "calendar",
  "calendly",
  "canva",
  "chrome-devtools",
  "claude-code",
  "clickup",
  "cloudflare",
  "codex",
  "context7",
  "cursor",
  "deepwiki",
  "discord",
  "docker-hub",
  "drive",
  "dropbox",
  "exa",
  "figma",
  "firecrawl",
  "fireflies",
  "gemini-cli",
  "github",
  "gitlab",
  "gmail",
  "google-analytics",
  "google-search-console",
  "google-sheets",
  "google-tasks",
  "granola",
  "hermes",
  "hubspot",
  "huggingface",
  "intercom",
  "linear",
  "mailchimp",
  "make",
  "miro",
  "monday",
  "mongodb",
  "n8n",
  "neon",
  "notion",
  "obsidian",
  "openclaw",
  "opencode",
  "paypal",
  "perplexity",
  "pi",
  "playwright",
  "postgresql",
  "posthog",
  "sentry",
  "shopify-dev",
  "slack",
  "stripe",
  "supabase",
  "tavily",
  "telegram",
  "ticktick",
  "todoist",
  "trello",
  "vercel",
  "webflow",
  "youtube",
  "zapier",
]);

// Logos that ship a dedicated /logos/<id>-dark.svg variant for dark surfaces.
const DARK_VARIANTS = new Set([
  "aws",
  "codex",
  "cursor",
  "firecrawl",
  "github",
  "granola",
  "hermes",
  "intercom",
  "mailchimp",
  "mongodb",
  "opencode",
  "pi",
  "sentry",
  "vercel",
]);

const ALIASES: Record<string, string> = {
  "google-drive": "drive",
  "google-calendar": "calendar",
  claude: "claude-code",
  "google-gemini": "gemini-cli",
  gemini: "gemini-cli",
  openai: "codex",
};

function RemoteIcon({
  id,
  url,
  fallback,
}: {
  id: string;
  url?: string | null;
  fallback: React.ReactNode;
}) {
  const [index, setIndex] = useState(0);
  const simpleSlug = id.replace(/[^a-z0-9]/g, "");
  // Prefer icon-only sources (never full wordmarks): explicit URL -> svgl -> Iconify *-icon -> Simple Icons.
  const sources = [
    url,
    `https://svgl.app/library/${id}.svg`,
    `https://api.iconify.design/logos/${id}-icon.svg`,
    simpleSlug ? `https://cdn.simpleicons.org/${simpleSlug}` : null,
  ].filter((source): source is string => Boolean(source));

  if (index >= sources.length) {
    return <>{fallback}</>;
  }

  return (
    <img
      src={sources[index]}
      alt=""
      className="h-full w-full object-contain p-[17.5%]"
      onError={() => setIndex((current) => current + 1)}
    />
  );
}

function LocalLogo({ id }: { id: string }) {
  if (DARK_VARIANTS.has(id)) {
    return (
      <>
        <img
          src={`/logos/${id}.svg`}
          alt=""
          className="block h-full w-full object-contain p-[17.5%] dark:hidden"
        />
        <img
          src={`/logos/${id}-dark.svg`}
          alt=""
          className="hidden h-full w-full object-contain p-[17.5%] dark:block"
        />
      </>
    );
  }
  return <img src={`/logos/${id}.svg`} alt="" className="h-full w-full object-contain p-[17.5%]" />;
}

export default function AppIcon({
  name,
  small = false,
  size,
  url,
  className,
}: {
  name: string;
  small?: boolean;
  size?: "sm" | "md" | "lg";
  url?: string | null;
  className?: string;
}) {
  const raw = name.toLowerCase();
  const id = ALIASES[raw] ?? raw;
  const letter = (name.trim()[0] ?? "?").toUpperCase();
  const hasLocal = LOCAL_LOGOS.has(id);
  const resolved = size ?? (small ? "sm" : "md");

  return (
    <span
      aria-hidden
      className={
        "flex shrink-0 items-center justify-center overflow-hidden bg-content1 font-semibold tracking-tight text-foreground shadow-raised dark:bg-default-100 " +
        (resolved === "sm"
          ? "size-7 rounded-lg text-xs "
          : resolved === "lg"
            ? "size-12 rounded-2xl text-lg "
            : "size-10 rounded-xl text-base ") +
        (className ?? "")
      }
    >
      {hasLocal && !url ? (
        <LocalLogo id={id} />
      ) : (
        <RemoteIcon
          key={id + (url ?? "")}
          id={id}
          url={url}
          fallback={hasLocal ? <LocalLogo id={id} /> : letter}
        />
      )}
    </span>
  );
}
