export const ROUTES = ["onboarding", "permissions", "general", "hotkeys", "translate", "provider", "agents", "history", "about"] as const;
export type Route = (typeof ROUTES)[number];

/** Sections listed in the sidebar, in order (spec §4.3). `permissions` opens only from errors. */
export const NAV_ROUTES: Route[] = ["general", "hotkeys", "translate", "provider", "agents", "history", "about"];

/** Without dictation (Windows): General, Agents and About. */
export function navRoutes(dictation: boolean): Route[] {
  return dictation ? NAV_ROUTES : NAV_ROUTES.filter((r) => r === "general" || r === "agents" || r === "about");
}

/** A page this Utter does not have opens General instead. */
export function allowedRoute(r: Route, dictation: boolean): Route {
  return dictation || r === "onboarding" || navRoutes(false).includes(r) ? r : "general";
}

export function parseRoute(hash: string): Route {
  const r = hash.replace(/^#\/?/, "");
  return (ROUTES as readonly string[]).includes(r) ? (r as Route) : "general";
}
