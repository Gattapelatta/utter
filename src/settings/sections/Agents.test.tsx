// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import type { AgentsStatus, Settings } from "../../lib/types";
import { useApp } from "../../lib/store";

let status: AgentsStatus;
const invoke = vi.fn(async (cmd: string, _args?: unknown): Promise<unknown> => {
  if (cmd === "agents_status") return status;
  return undefined;
});
vi.mock("@tauri-apps/api/core", () => ({ invoke: (cmd: string, args?: unknown) => invoke(cmd, args) }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));

const { Agents } = await import("./Agents");
const { AgentToggles } = await import("./AgentToggles");

const base: Settings = {
  schema_version: 1,
  record_mode: "Hold",
  insert_method: "Paste",
  speech_language: null,
  cleanup: true,
  paragraphs: false,
  autostart: false,
  theme: "Dark",
  ui_language: "Ru",
  translate_style: "Business",
  provider: "Gemini",
  hotkeys: { dictation: "RightAlt", translate: "RightMeta" },
  history_enabled: true,
  onboarding_done: true,
  notch_drop: true,
  agents: { claude_code: false, codex: false },
  agents_codex_prev_notify: null,
};
const saved = () => invoke.mock.calls.filter((c) => c[0] === "save_settings").map((c) => (c[1] as { settings: Settings }).settings);

beforeEach(() => {
  invoke.mockClear();
  status = { detected: { claude_code: true, codex: true }, claude_code: { kind: "off" }, codex: { kind: "off" }, codex_heard: false };
  useApp.setState({ settings: { ...base }, lang: "ru", theme: "dark", systemDark: true, dictation: true });
});
afterEach(cleanup);

async function mount() {
  render(<Agents />);
  await act(async () => {});
}

describe("Agents section", () => {
  it("toggles_call_update_settings", async () => {
    await mount();
    expect(screen.getByRole("heading", { level: 1 }).textContent).toBe("Агенты");
    await act(async () => fireEvent.click(screen.getByRole("switch", { name: "Claude Code" })));
    expect(saved().slice(-1)[0].agents).toEqual({ claude_code: true, codex: false });
    await act(async () => fireEvent.click(screen.getByRole("switch", { name: "Codex" })));
    expect(saved().slice(-1)[0].agents?.codex).toBe(true);
    // The status is read again after a change: the files were just written.
    expect(invoke.mock.calls.filter((c) => c[0] === "agents_status").length).toBeGreaterThan(1);
  });

  it("missing_agent_disables_toggle_with_text", async () => {
    status = { ...status, detected: { claude_code: false, codex: true } };
    await mount();
    const sw = screen.getByRole("switch", { name: "Claude Code" }) as HTMLButtonElement;
    expect(sw.disabled).toBe(true);
    expect(screen.getByText("Не нашёл Claude Code на этом Mac")).toBeTruthy();
  });

  it("without dictation it is a computer, not a Mac", async () => {
    useApp.setState({ dictation: false });
    status = { ...status, detected: { claude_code: false, codex: false } };
    await mount();
    expect(screen.getByText("Не нашёл Claude Code на этом компьютере")).toBeTruthy();
    expect(screen.getByText("Не нашёл Codex на этом компьютере")).toBeTruthy();
    expect(document.body.textContent).not.toContain("Mac");
  });

  it("broken_link_shows_error", async () => {
    useApp.setState({ settings: { ...base, agents: { claude_code: true, codex: false } } });
    status = { ...status, claude_code: { kind: "broken", message: "expected value at line 1" } };
    await mount();
    expect(screen.getByText("Не смог подключиться: файл настроек Claude Code повреждён")).toBeTruthy();
  });

  it("no_summary_row", async () => {
    // «Итог одной строкой» is gone (the user's call 2026-11-13).
    await mount();
    expect(screen.queryByText(/Итог одной строкой/)).toBeNull();
  });

  it("settings_list_agents_as_rows_switch_on_the_right", async () => {
    // The user 2026-11-15: in the settings the agents go one under another, the switch at the right.
    await mount();
    const rows = Array.from(document.querySelectorAll("[data-agent-row]")) as HTMLElement[];
    expect(rows.map((r) => r.querySelector("[data-agent-name]")?.textContent)).toEqual(["Claude Code", "Codex"]);
    for (const r of rows) {
      expect(r.querySelector("svg, img")).toBeTruthy();
      expect((r.lastElementChild as HTMLElement).getAttribute("role")).toBe("switch");
    }
    expect(document.querySelectorAll("[data-agent-col]").length).toBe(0);
    // No explanations under the names (the user 2026-11-13).
    expect(screen.queryByText(/Капля скажет/)).toBeNull();
  });

  it("onboarding_keeps_two_columns", async () => {
    render(<AgentToggles onboarding />);
    await act(async () => {});
    expect(Array.from(document.querySelectorAll("[data-agent-col]")).map((c) => c.textContent)).toEqual(["Claude Code", "Codex"]);
  });

  it("codex_mark_is_the_codex_cloud", async () => {
    // The user 2026-11-15: Codex's own mark (the blue cloud), visible in both themes.
    await mount();
    const img = document.querySelector('[data-agent-row="codex"] img') as HTMLImageElement;
    expect(img.getAttribute("src")).toMatch(/codex-cloud/);
  });

  it("onboarding_hides_missing_agent", async () => {
    status = { ...status, detected: { claude_code: true, codex: false } };
    render(<AgentToggles onboarding />);
    await act(async () => {});
    expect(Array.from(document.querySelectorAll("[data-agent-col]")).map((c) => c.textContent)).toEqual(["Claude Code"]);
    cleanup();
    await mount();
    expect(document.querySelectorAll("[data-agent-row]").length).toBe(2);
    expect((screen.getByRole("switch", { name: "Codex" }) as HTMLButtonElement).disabled).toBe(true);
    expect(screen.getByText("Не нашёл Codex на этом Mac")).toBeTruthy();
  });

  it("switch_takes_brand_colour_when_on", async () => {
    useApp.setState({ settings: { ...base, agents: { claude_code: true, codex: true } } });
    await mount();
    const bg = (name: string) => (screen.getByRole("switch", { name }) as HTMLElement).style.background;
    expect(bg("Claude Code")).toBe("rgb(217, 119, 87)");
    expect(bg("Codex")).toBe("rgb(76, 110, 245)");
    cleanup();
    useApp.setState({ settings: { ...base } });
    await mount();
    expect(bg("Claude Code")).toBe("");
  });

  it("codex_unsupported_path_says_so_without_the_trust_hint", async () => {
    // Windows: the path to the user's folder has no command that every shell understands.
    useApp.setState({ settings: { ...base, agents: { claude_code: false, codex: true } } });
    status = { ...status, codex: { kind: "unsupported_path" } };
    await mount();
    const text = screen.getByText("Не смог подключить Codex: путь к папке пользователя не поддерживается");
    expect(text.className).toContain("text-danger");
    expect(screen.queryByText("В Codex: Settings → Hooks → доверить Utter")).toBeNull();
    cleanup();
    useApp.setState({ lang: "en" });
    await mount();
    expect(screen.getByText("Couldn't connect Codex: the path to your user folder isn't supported")).toBeTruthy();
  });

  it("not_connected_does_not_blame_the_settings_file", async () => {
    // Windows: no helper, or a file that cannot be read or written — the file itself is fine.
    useApp.setState({ settings: { ...base, agents: { claude_code: true, codex: true } } });
    const link = { kind: "not_connected" as const, message: "utter-agent not found" };
    status = { ...status, claude_code: link, codex: link };
    await mount();
    const text = screen.getByText("Не смог подключить Claude Code. Выключи его и включи снова. Не поможет — скопируй диагностику в разделе „О приложении“");
    expect(text.className).toContain("text-danger");
    expect(document.body.textContent).not.toContain("повреждён");
    expect(screen.queryByText("В Codex: Settings → Hooks → доверить Utter")).toBeNull();
    cleanup();
    useApp.setState({ lang: "en" });
    await mount();
    expect(screen.getByText("Couldn't connect Claude Code. Turn it off and on again. If that doesn't help, copy the diagnostics in About")).toBeTruthy();
  });

  it("codex_trust_hint_only_while_unheard", async () => {
    const hint = () => screen.queryByText("В Codex: Settings → Hooks → доверить Utter");
    useApp.setState({ settings: { ...base, agents: { claude_code: false, codex: true } } });
    await mount();
    expect(hint()).toBeTruthy();
    cleanup();
    status = { ...status, codex_heard: true };
    await mount();
    expect(hint()).toBeNull();
    cleanup();
    status = { ...status, codex_heard: false };
    useApp.setState({ settings: { ...base } });
    await mount();
    expect(hint()).toBeNull();
  });

  it("trust_hint_goes_when_the_window_comes_back", async () => {
    // Final review 2026-11-14: the user trusts the hooks in Codex and comes back to the open
    // window; the hint must go without reopening the section.
    useApp.setState({ settings: { ...base, agents: { claude_code: false, codex: true } } });
    await mount();
    expect(screen.getByText("В Codex: Settings → Hooks → доверить Utter")).toBeTruthy();
    status = { ...status, codex_heard: true };
    await act(async () => {
      window.dispatchEvent(new Event("focus"));
    });
    expect(screen.queryByText("В Codex: Settings → Hooks → доверить Utter")).toBeNull();
  });

  it("onboarding_waits_for_the_status", async () => {
    // Final review 2026-11-14: both columns showed for a moment, then the missing one vanished.
    let answer: (s: AgentsStatus) => void = () => {};
    invoke.mockImplementation(async (cmd: string) => (cmd === "agents_status" ? new Promise((r) => (answer = r)) : undefined));
    render(<AgentToggles onboarding />);
    await act(async () => {});
    expect(document.querySelectorAll("[data-agent-col]").length).toBe(0);
    await act(async () => answer({ ...status, detected: { claude_code: true, codex: false } }));
    expect(document.querySelectorAll("[data-agent-col]").length).toBe(1);
    invoke.mockImplementation(async (cmd: string) => (cmd === "agents_status" ? status : undefined));
  });
});

