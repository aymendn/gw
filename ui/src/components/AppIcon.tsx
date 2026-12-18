import { useState } from "react";

const colors: Record<string, string> = {
  gmail: "#e94235",
  calendar: "#4285f4",
  drive: "#159763",
  "google-tasks": "#246beb",
  youtube: "#f00",
  notion: "#151515",
  clickup: "#834fff",
  linear: "#5e6ad2",
  atlassian: "#1868db",
  ticktick: "#4967eb",
  todoist: "#e44332",
  apify: "#ff8a29",
  github: "#202127",
  slack: "#611f69",
  figma: "#161616",
  canva: "#00aabb",
  airtable: "#f59f00",
  dropbox: "#0061ff",
  stripe: "#635bff",
  supabase: "#16aa76",
  vercel: "#111",
  exa: "#1756f6",
  firecrawl: "#fb6012",
  context7: "#108447",
  cloudflare: "#f48120",
  sentry: "#46315c",
  posthog: "#ed5521",
  hubspot: "#ff754d",
  granola: "#577842",
  fireflies: "#943cda",
  miro: "#ffc900",
  webflow: "#146ef5",
  monday: "#e94068",
  "claude-code": "#d97757",
  codex: "#148877",
  cursor: "#141414",
  opencode: "#555",
  "gemini-cli": "#4982ef",
};
const marks: Record<string, React.ReactNode> = {
  github: (
    <svg viewBox="0 0 16 16" fill="white">
      <path d="M8 0C3.58 0 0 3.58 0 8c0 3.54 2.29 6.53 5.47 7.59.4.07.55-.17.55-.38 0-.19-.01-.82-.01-1.49-2.01.37-2.53-.49-2.69-.94-.09-.23-.48-.94-.82-1.13-.28-.15-.68-.52-.01-.53.63-.01 1.08.58 1.23.82.72 1.21 1.87.87 2.33.66.07-.52.28-.87.51-1.07-1.78-.2-3.64-.89-3.64-3.95 0-.87.31-1.59.82-2.15-.08-.2-.36-1.02.08-2.12 0 0 .67-.21 2.2.82.64-.18 1.32-.27 2-.27s1.36.09 2 .27c1.53-1.04 2.2-.82 2.2-.82.44 1.1.16 1.92.08 2.12.51.56.82 1.27.82 2.15 0 3.07-1.87 3.75-3.65 3.95.29.25.54.73.54 1.48 0 1.07-.01 1.93-.01 2.2 0 .21.15.46.55.38A8.01 8.01 0 0 0 16 8c0-4.42-3.58-8-8-8Z" />
    </svg>
  ),
  calendar: (
    <>
      <rect width="24" height="24" rx="4" fill="#4285f4" />
      <path fill="#34a853" d="M4 20h16l-4 4H4z" />
      <path fill="#fbbc04" d="M20 4h4v12l-4 4z" />
      <path fill="#ea4335" d="M20 20v-4h4l-8 8v-4z" />
      <path fill="white" d="M4 4h16v16H4z" />
      <text x="5" y="16" fontSize="12" fill="#2962d8">
        31
      </text>
    </>
  ),
  slack: (
    <>
      {["#36c5f0", "#2eb67d", "#ecb22e", "#e01e5a"].map((c, i) => (
        <g key={c} transform={"rotate(" + i * 90 + " 12 12)"} fill={c}>
          <rect x="1" y="7" width="10" height="4.5" rx="2.25" />
          <circle cx="8.75" cy="3.75" r="2.25" />
        </g>
      ))}
    </>
  ),
  dropbox: (
    <path
      fill="white"
      d="M6 2l6 4-6 4-6-4zm12 0 6 4-6 4-6-4zM6 10l6 4-6 4-6-4zm12 0 6 4-6 4-6-4zm-6 5 6 4-6 4-6-4z"
    />
  ),
  linear: (
    <>
      <circle cx="12" cy="12" r="11" fill="white" />
      <path d="M0 4l20 20M0 10l14 14M0 16l8 8" stroke="#5e6ad2" strokeWidth="1.8" />
    </>
  ),
  "google-tasks": (
    <>
      <circle cx="11" cy="13" r="8" fill="none" stroke="#4285f4" strokeWidth="4" />
      <path d="m5 10 6 6L22 3" fill="none" stroke="#154dc1" strokeWidth="4" />
      <circle cx="5" cy="10" r="2" fill="#fbbc04" />
    </>
  ),
  gmail: (
    <g fill="none" strokeWidth="4">
      <path stroke="#4285f4" d="M3 21V6" />
      <path stroke="#34a853" d="M21 21V6" />
      <path stroke="#ea4335" d="M2 5l10 8 10-8" />
      <path stroke="#fbbc04" d="M19 7l3-2" />
    </g>
  ),
  drive: (
    <>
      <path fill="#0f9d58" d="M1 16 9 2h6L4 22z" />
      <path fill="#fbbc04" d="M9 2h6l8 14h-7z" />
      <path fill="#4285f4" d="M4 22l3-6h16l-3 6z" />
    </>
  ),
  youtube: (
    <>
      <rect y="4" width="24" height="16" rx="5" fill="red" />
      <path fill="white" d="M10 8v8l7-4z" />
    </>
  ),
  figma: (
    <>
      {["#f24e1e", "#ff7262", "#a259ff", "#1abcfe", "#0acf83"].map((c, i) => (
        <circle key={c} cx={8 + (i % 2) * 8} cy={4 + Math.floor(i / 2) * 8} r="4" fill={c} />
      ))}
    </>
  ),
  vercel: <path d="M12 2 24 22H0Z" fill="white" />,
  todoist: <path d="m2 6 6 3 14-7M2 12l6 3 14-7M2 18l6 3 14-7" stroke="white" strokeWidth="2" fill="none" />,
  clickup: (
    <>
      <path d="m5 10 7-6 7 6" stroke="#ff486c" strokeWidth="4" fill="none" />
      <path d="M3 14Q12 26 21 14" stroke="#8055ff" strokeWidth="4" fill="none" />
    </>
  ),
  notion: (
    <text x="2" y="21" fontFamily="serif" fontWeight="bold" fontSize="26" fill="white">
      N
    </text>
  ),
};
// Iconify's Logos collection provides full-color marks; Simple Icons supplies a
// broader, regularly updated monochrome collection. Keep local marks offline.
function IconImage({ fallback, url, id }: { fallback: React.ReactNode; url?: string | null; id: string }) {
  const [index, setIndex] = useState(0);
  const aliases: Record<string, string> = { drive: "google-drive", calendar: "google-calendar", "claude-code": "claude", "gemini-cli": "google-gemini" };
  const slug = aliases[id] ?? id;
  const simpleSlug = slug.replace(/[^a-z0-9]/g, "");
  const sources = [url, `https://api.iconify.design/logos/${slug}.svg`, `https://cdn.simpleicons.org/${simpleSlug}`].filter((source): source is string => Boolean(source));
  return index < sources.length
    ? <img src={sources[index]} alt="" className="h-full w-full rounded-[inherit] object-contain p-[16%]" onError={() => setIndex((current) => current + 1)} />
    : fallback;
}

export default function AppIcon({ name, small = false, url }: { name: string; small?: boolean; url?: string | null }) {
  const id = name.toLowerCase().replace(/^google-(drive|calendar)$/, "$1");
  const bg = ["gmail", "drive", "youtube", "clickup", "google-tasks", "slack", "calendar"].includes(id)
    ? "white"
    : (colors[id] ?? "#66738b");
  return (
    <span
      aria-hidden
      className={
        "grid shrink-0 place-items-center font-bold tracking-tight shadow-card " +
        (small ? "size-7 rounded-lg text-sm" : "size-11 rounded-xl text-xl")
      }
      style={{ background: bg, color: id === "miro" ? "black" : "white" }}
    >
      <IconImage key={id + (url ?? "")} id={id} url={url} fallback={marks[id] ? (
        <svg viewBox="0 0 24 24" className="w-[68%]">{marks[id]}</svg>
      ) : id[0]?.toUpperCase()} />
    </span>
  );
}
