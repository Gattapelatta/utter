import { ClockCounterClockwise, Info, Key, Keyboard, Robot, SlidersHorizontal, Translate, type Icon } from "@phosphor-icons/react";
import { useT } from "../i18n";
import { Logo } from "./Logo";
import { useApp } from "../lib/store";
import { navRoutes, type Route } from "./routes";

const ICONS: Partial<Record<Route, Icon>> = {
  general: SlidersHorizontal,
  hotkeys: Keyboard,
  translate: Translate,
  provider: Key,
  agents: Robot,
  history: ClockCounterClockwise,
  about: Info,
};

/**
 * The logo sits under the traffic lights (on Windows, with its own title bar, at the top); the section list is centred on the window's
 * height (equal space above and below it, §4.3), whatever the window size.
 */
export function Sidebar({ route, onGo }: { route: Route; onGo: (r: Route) => void }) {
  const t = useT();
  const dictation = useApp((s) => s.dictation);
  return (
    <nav className="relative h-full w-[232px] shrink-0">
      {dictation ? <div data-tauri-drag-region className="h-[52px]" /> : <div className="h-5" />}
      <Logo />
      <ul data-nav className="absolute inset-x-0 top-1/2 m-0 -translate-y-1/2 list-none px-4 py-0">
        {navRoutes(dictation).map((r) => {
          const Icon = ICONS[r]!;
          const on = r === route;
          return (
            <li key={r}>
              <button
                type="button"
                data-intro-item
                aria-current={on ? "page" : undefined}
                onClick={() => onGo(r)}
                className={`nav-item flex h-9 w-full items-center gap-2.5 rounded-lg px-3 text-left text-[14px] ${on ? "text-text" : "text-text-secondary"}`}
              >
                <Icon size={18} weight={on ? "regular" : "light"} aria-hidden />
                {t(`nav.${r}`)}
              </button>
            </li>
          );
        })}
      </ul>
    </nav>
  );
}
