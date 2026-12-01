import { useCallback, useEffect, useRef, useState } from "react";
import { Stage } from "./Stage";
import { useClock } from "./useClock";
import { FLOATING, type Notch } from "./drop/islandMotion";
import { events, ipc } from "../lib/ipc";
import { useApp } from "../lib/store";
import type { AgentView, DraftParts, OverlayState } from "../lib/types";
import { visibleDraft, type TaggedDraft } from "./visibleDraft";

export function Overlay() {
  const [state, setState] = useState<OverlayState>({ kind: "hidden" });
  const [rest, setRest] = useState(false);
  // ~30 levels a second while recording: kept out of React state so they never redraw the island
  // (each redraw kept ~8 KB in WebKit: 55 MB over 7000 levels). The Drop reads it every frame.
  const level = useRef(0);
  const setLevel = useCallback((l: number) => {
    level.current = l;
  }, []);
  const readLevel = useCallback(() => level.current, []);
  const [notch, setNotch] = useState<Notch>(null);
  const [draft, setDraft] = useState<TaggedDraft | null>(null);
  const [agents, setAgents] = useState<AgentView>({ rows: [], card: null, paused: false });
  const [hover, setHover] = useState(false);
  // The recording on screen, for tagging drafts as they arrive.
  const recordingStart = useRef<number | null>(null);
  if (state.kind === "recording") recordingStart.current = state.started_at_ms;
  const visible = state.kind !== "hidden" && state.kind !== "cancelled";
  const now = useClock(visible);

  useEffect(() => {
    const stopStore = useApp.getState().init();
    const un0 = events.overlayScreen((s) => setNotch(s.floating ? FLOATING : s.notch));
    const un1 = events.overlayState((s) => setState(s));
    // Speech RMS rarely exceeds ~0.3; scale so normal speech reaches ~1.
    const un2 = events.overlayLevel((l) => setLevel(Math.min(1, Math.sqrt(l) * 2.2)));
    const un3 = events.overlayRest((r) => setRest(r.shown));
    const un4 = events.overlayDraft((d) => setDraft(d ? { parts: d, start: recordingStart.current } : null));
    const un5 = events.agents(setAgents);
    const un6 = events.agentHover((h) => setHover(h.over));
    // Events sent before these listeners existed are lost: ask for the ears again.
    Promise.all([un0, un3]).then(() => ipc.overlayReady().catch(() => {}));
    un5.then(() => ipc.agentsView().then(setAgents).catch(() => {}));
    // Diagnostics: whether WebKit treats the page as visible when the pill is shown.
    const vis = () => ipc.uiLog("info", `overlay page ${document.visibilityState}`).catch(() => {});
    document.addEventListener("visibilitychange", vis);
    return () => {
      stopStore.then((f) => f());
      un0.then((f) => f());
      un1.then((f) => f());
      un2.then((f) => f());
      un3.then((f) => f());
      un4.then((f) => f());
      un5.then((f) => f());
      un6.then((f) => f());
      document.removeEventListener("visibilitychange", vis);
    };
  }, []);

  // Windows makes the whole page larger with its «Text size» (not only with the display's scale):
  // Utter gives the window the same size. A change of either resizes the page.
  const floats = notch?.floating === true;
  useEffect(() => {
    if (!floats) return;
    const tell = () => void ipc.overlayScale(window.devicePixelRatio).catch(() => {});
    tell();
    window.addEventListener("resize", tell);
    return () => window.removeEventListener("resize", tell);
  }, [floats]);

  // Budget §8.4: report the first painted frame of each new recording.
  const wasRecording = useRef(false);
  useEffect(() => {
    const recording = state.kind === "recording";
    if (recording && !wasRecording.current) {
      // A new recording never shows the last one's draft.
      setDraft(null);
      requestAnimationFrame(() => requestAnimationFrame(() => ipc.overlayPainted().catch(() => {})));
    }
    wasRecording.current = recording;
  }, [state]);

  const onClick = () => {
    if (state.kind === "error" && state.action) ipc.overlayAction(state.action);
  };

  return (
    <>
      <Stage
        state={state}
        rest={rest}
        notch={notch}
        level={readLevel}
        now={now}
        onClick={onClick}
        draft={visibleDraft(state, draft)}
        agents={agents}
        hover={hover}
      />
      {import.meta.env.DEV && (
        <DevStates onState={setState} onLevel={setLevel} onNotch={setNotch} onRest={setRest} onDraft={(d) => setDraft(d ? { parts: d, start: recordingStart.current } : null)} />
      )}
    </>
  );
}

/** Development-only buttons to walk through every pill state in a browser. */
function DevStates({
  onState,
  onLevel,
  onNotch,
  onRest,
  onDraft,
}: {
  onState: (s: OverlayState) => void;
  onLevel: (l: number) => void;
  onNotch: (n: Notch) => void;
  onRest: (f: (r: boolean) => boolean) => void;
  onDraft: (d: DraftParts | null) => void;
}) {
  const [on, setOn] = useState(false);
  useEffect(() => {
    if (!on) return;
    const t = setInterval(() => onLevel(Math.random() < 0.1 ? 0.05 : 0.3 + Math.random() * 0.7), 120);
    return () => clearInterval(t);
  }, [on, onLevel]);
  const now = Date.now();
  const states: [string, OverlayState][] = [
    ["rec", { kind: "recording", mode: "Dictation", style: "Business", started_at_ms: now, warn: false, pending: 0 }],
    ["rec EN+2", { kind: "recording", mode: "Translate", style: "Casual", started_at_ms: now - 571_000, warn: true, pending: 2 }],
    ["proc", { kind: "processing", pending: 1, since_ms: now }],
    ["done", { kind: "done", outcome: "pasted", degraded: false }],
    ["copied", { kind: "done", outcome: "copied", degraded: false }],
    ["slow", { kind: "processing", pending: 1, since_ms: now - 5_000 }],
    ["err", { kind: "error", message_key: "rate_limited", action: null, minutes: 12, provider: "Gemini" }],
    ["no key", { kind: "error", message_key: "no_key", action: "open_provider", minutes: null, provider: null }],
    ["hide", { kind: "hidden" }],
    ["esc", { kind: "cancelled" }],
  ];
  return (
    <div style={{ position: "fixed", bottom: 4, left: 4, display: "flex", gap: 4, flexWrap: "wrap" }}>
      {states.map(([name, s]) => (
        <button key={name} onClick={() => onState(s)}>{name}</button>
      ))}
      <button onClick={() => setOn((v) => !v)}>levels</button>
      <button onClick={() => onNotch({ width: 179, height: 32 })}>notch</button>
      <button onClick={() => onNotch(null)}>no notch</button>
      <button onClick={() => onNotch(FLOATING)}>floating</button>
      <button onClick={() => onRest((r) => !r)}>rest</button>
      <button onClick={() => onDraft({ settled: "Привет, слушай, я посмотрела отчёт по продажам за сентябрь.", interim: "В целом всё" })}>draft</button>
      <button onClick={() => onDraft(null)}>no draft</button>
    </div>
  );
}
