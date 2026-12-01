// @vitest-environment jsdom
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { Settings } from "./types";

const listeners: Record<string, (e: { payload: unknown }) => void> = {};
const saved: Settings[] = [];
let info: () => Promise<unknown> = async () => undefined;

const base: Settings = {
  schema_version: 1,
  record_mode: "Hold",
  insert_method: "Paste",
  speech_language: "ru",
  cleanup: true,
  paragraphs: false,
  autostart: false,
  theme: "Dark",
  ui_language: "Auto",
  translate_style: "Business",
  provider: "Gemini",
  hotkeys: { dictation: "RightAlt", translate: "RightMeta" },
  history_enabled: true,
  onboarding_done: false,
  notch_drop: true,
};

vi.mock("@tauri-apps/api/core", () => ({
  invoke: vi.fn(async (cmd: string, args?: { settings: Settings }) => {
    if (cmd === "app_info") return info();
    if (cmd === "get_settings") return { ...base };
    if (cmd === "save_settings" && args) saved.push(args.settings);
  }),
}));
vi.mock("@tauri-apps/api/event", () => ({
  listen: vi.fn(async (name: string, cb: (e: { payload: unknown }) => void) => {
    listeners[name] = cb;
    return () => delete listeners[name];
  }),
}));

const { useApp } = await import("./store");

beforeEach(() => {
  saved.length = 0;
  info = async () => undefined;
  useApp.setState({ settings: null, dictation: true });
});

describe("store", () => {
  it("store applies patches on top of the latest broadcast settings", async () => {
    await useApp.getState().init();
    listeners["ui://settings"]({ payload: { ...base, record_mode: "Toggle" } });
    await useApp.getState().update({ theme: "Light" });
    expect(saved[saved.length - 1]).toMatchObject({ record_mode: "Toggle", theme: "Light" });
  });

  it("store knows whether there is dictation before any page has its settings", async () => {
    // Windows: a page must never show dictation for a moment.
    info = () => new Promise((r) => setTimeout(() => r({ version: "0.3.0", os: "Windows 11", dictation: false }), 20));
    const seen: [boolean, boolean][] = [];
    const stop = useApp.subscribe((s) => seen.push([s.settings !== null, s.dictation]));
    await useApp.getState().init();
    stop();
    expect(useApp.getState().dictation).toBe(false);
    expect(seen.filter(([loaded]) => loaded).every(([, dictation]) => !dictation)).toBe(true);
    expect(useApp.getState().settings).not.toBeNull();
  });

  it("without an answer there is dictation, as on the Mac", async () => {
    for (const answer of [async () => undefined, async () => ({ version: "0.3.0", os: "macOS" }), () => Promise.reject(new Error("no"))]) {
      info = answer;
      useApp.setState({ settings: null, dictation: false });
      await useApp.getState().init();
      expect(useApp.getState().dictation).toBe(true);
      expect(useApp.getState().settings).not.toBeNull();
    }
  });

  it("store resolves theme and language from settings", async () => {
    await useApp.getState().init();
    useApp.getState().applyRemote({ ...base, theme: "Light", ui_language: "En" });
    expect(useApp.getState().theme).toBe("light");
    expect(useApp.getState().lang).toBe("en");
    expect(document.documentElement.dataset.theme).toBe("light");
  });
});
