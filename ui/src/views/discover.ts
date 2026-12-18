import type { CatalogApp } from "@/api";

export const sources = ["Official", "Community"] as const;
export const connections = ["OAuth", "API key", "Local"] as const;
export type Source = (typeof sources)[number];
export type Connection = (typeof connections)[number];

export function matchesDiscover(app: CatalogApp, source: Source | null, connection: Connection | null) {
  if (source && source !== (app.community ? "Community" : "Official")) return false;
  switch (connection) {
    case "OAuth":
      return app.auth_kind === "oauth";
    case "Local":
      return app.auth_kind === "local";
    case "API key":
      // Local servers can also require an API key or a provider token.
      return app.auth_kind === "key" || app.credential === "API key" || !!app.credential?.endsWith(" token");
    default:
      return true;
  }
}
