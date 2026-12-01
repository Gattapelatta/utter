import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import type { AgentsStatus, AgentView, DraftParts, SessionKey, FreeLimits, HistoryEntry, KeyId, Mode, OverlayState, PermissionsStatus, ProviderKind, Settings, TrialOutcome, UpdateState, UsageDay } from "./types";

/** `dictation`: whether this Utter has it (the Mac's does, the Windows one not yet). */
export type AppInfo = { version: string; os: string; dictation?: boolean };

/** A rectangle in the overlay window's points. */
export type Zone = { x: number; y: number; w: number; h: number };

export const ipc = {
  getSettings: () => invoke<Settings>("get_settings"),
  saveSettings: (settings: Settings) => invoke<void>("save_settings", { settings }),
  setApiKey: (provider: ProviderKind, key: string) => invoke<void>("set_api_key", { provider, key }),
  apiKeyMask: (provider: ProviderKind) => invoke<string | null>("api_key_mask", { provider }),
  clipboardKey: (provider: ProviderKind) => invoke<string | null>("clipboard_key", { provider }),
  verifyKey: (provider: ProviderKind) => invoke<void>("verify_key", { provider }),
  captureKey: () => invoke<KeyId>("capture_key"),
  cancelCapture: () => invoke<void>("cancel_capture"),
  setTrial: (on: boolean) => invoke<void>("set_trial", { on }),
  freeLimits: (provider: ProviderKind) => invoke<FreeLimits | null>("free_limits", { provider }),
  permissionsStatus: () => invoke<PermissionsStatus>("permissions_status"),
  requestMicrophone: () => invoke<boolean>("request_microphone"),
  openAccessibilitySettings: () => invoke<void>("open_accessibility_settings"),
  historyList: () => invoke<HistoryEntry[]>("history_list"),
  historyRetry: (id: number) => invoke<void>("history_retry", { id }),
  usageToday: () => invoke<UsageDay | null>("usage_today"),
  appInfo: () => invoke<AppInfo>("app_info"),
  copyDiagnostics: () => invoke<string>("copy_diagnostics"),
  overlayAction: (action: string) => invoke<void>("overlay_action", { action }),
  uiLog: (level: "info" | "error", message: string) => invoke<void>("ui_log", { level, message }),
  settingsReady: () => invoke<void>("settings_ready"),
  openSettings: (route: string | null) => invoke<void>("open_settings", { route }),
  openLink: (link: "gemini_key" | "groq_key" | "openai_key" | "github" | "releases") => invoke<void>("open_link", { link }),
  copyText: (text: string) => invoke<void>("copy_text", { text }),
  openMicrophoneSettings: () => invoke<void>("open_microphone_settings"),
  overlayPainted: () => invoke<void>("overlay_painted"),
  overlayReady: () => invoke<void>("overlay_ready"),
  updateState: () => invoke<UpdateState>("update_state"),
  checkUpdates: () => invoke<void>("check_updates"),
  installUpdate: () => invoke<void>("install_update"),
  overlayFrames: (avg: number, p95: number, max: number, count: number) =>
    invoke<void>("overlay_frames", { avg, p95, max, count }),
  agentsView: () => invoke<AgentView>("agents_view"),
  agentsStatus: () => invoke<AgentsStatus>("agents_status"),
  agentPermission: (id: number, choice: "allow" | "always" | "deny" | "open") => invoke<void>("agent_permission", { id, choice }),
  agentOpen: (key: SessionKey) => invoke<void>("agent_open", { key }),
  agentDismiss: () => invoke<void>("agent_dismiss"),
  agentHitZones: (zones: Zone[], island: Zone | null) => invoke<void>("agent_hit_zones", { zones, island }),
  overlayScale: (scale: number) => invoke<void>("overlay_scale", { scale }),
  agentSeen: (key: SessionKey) => invoke<void>("agent_seen", { key }),
};

/** The display the overlay is on: its notch, or (`floating`, Windows) an island of its own. */
export type OverlayScreen = { notch: { width: number; height: number } | null; floating?: boolean };

export const events = {
  overlayState: (cb: (s: OverlayState) => void): Promise<UnlistenFn> =>
    listen<OverlayState>("overlay://state", (e) => cb(e.payload)),
  overlayLevel: (cb: (level: number) => void): Promise<UnlistenFn> =>
    listen<number>("overlay://level", (e) => cb(e.payload)),
  overlayScreen: (cb: (s: OverlayScreen) => void): Promise<UnlistenFn> =>
    listen<OverlayScreen>("overlay://screen", (e) => cb(e.payload)),
  overlayDraft: (cb: (d: DraftParts | null) => void): Promise<UnlistenFn> =>
    listen<DraftParts | null>("overlay://draft", (e) => cb(e.payload)),
  overlayRest: (cb: (r: { shown: boolean }) => void): Promise<UnlistenFn> =>
    listen<{ shown: boolean }>("overlay://rest", (e) => cb(e.payload)),
  agents: (cb: (v: AgentView) => void): Promise<UnlistenFn> => listen<AgentView>("overlay://agents", (e) => cb(e.payload)),
  agentHover: (cb: (h: { over: boolean }) => void): Promise<UnlistenFn> =>
    listen<{ over: boolean }>("overlay://agent-hover", (e) => cb(e.payload)),
  update: (cb: (s: UpdateState) => void): Promise<UnlistenFn> => listen<UpdateState>("ui://update", (e) => cb(e.payload)),
  hotkey: (cb: (e: { mode: Mode; down: boolean }) => void): Promise<UnlistenFn> =>
    listen<{ mode: Mode; down: boolean }>("ui://hotkey", (e) => cb(e.payload)),
  trial: (cb: (o: TrialOutcome) => void): Promise<UnlistenFn> => listen<TrialOutcome>("ui://trial", (e) => cb(e.payload)),
  history: (cb: () => void): Promise<UnlistenFn> => listen("ui://history", () => cb()),
  settings: (cb: (s: Settings) => void): Promise<UnlistenFn> => listen<Settings>("ui://settings", (e) => cb(e.payload)),
  navigate: (cb: (route: string) => void): Promise<UnlistenFn> => listen<string>("ui://navigate", (e) => cb(e.payload)),
};
