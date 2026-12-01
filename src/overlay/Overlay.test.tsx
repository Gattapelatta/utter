// @vitest-environment jsdom
import { afterEach, describe, expect, it, vi } from "vitest";
import { act, cleanup, render } from "@testing-library/react";

type Level = number | (() => number);
const stage = vi.hoisted(() => ({ renders: 0, level: null as unknown, notch: undefined as unknown }));
type Screen = { notch: { width: number; height: number } | null; floating?: boolean };
const overlayScale = vi.hoisted(() => vi.fn(() => Promise.resolve()));
const handlers = vi.hoisted(() => ({ level: null as null | ((l: number) => void), screen: null as null | ((s: Screen) => void) }));

vi.mock("./Stage", () => ({
  Stage: (p: { level: Level; notch: unknown }) => {
    stage.renders++;
    stage.level = p.level;
    stage.notch = p.notch;
    return null;
  },
}));
vi.mock("../lib/store", () => ({ useApp: { getState: () => ({ init: () => Promise.resolve(() => {}) }) } }));
vi.mock("../lib/ipc", () => {
  const none = () => Promise.resolve(() => {});
  return {
    events: {
      overlayState: none,
      overlayScreen: (cb: (s: Screen) => void) => {
        handlers.screen = cb;
        return Promise.resolve(() => {});
      },
      overlayRest: none,
      overlayDraft: none,
      agents: none,
      agentHover: none,
      overlayLevel: (cb: (l: number) => void) => {
        handlers.level = cb;
        return Promise.resolve(() => {});
      },
    },
    ipc: { agentsView: () => new Promise(() => {}), overlayReady: () => Promise.resolve(), uiLog: () => Promise.resolve(), overlayPainted: () => Promise.resolve(), overlayScale },
  };
});

import { FLOATING } from "./drop/islandMotion";
import { Overlay } from "./Overlay";

afterEach(cleanup);

describe("Overlay", () => {
  it("draws the floating island only where Utter says it floats", async () => {
    render(<Overlay />);
    await act(async () => {});
    const notch = { width: 179, height: 32 };
    act(() => handlers.screen?.({ notch: null, floating: true }));
    expect(stage.notch).toEqual(FLOATING);
    act(() => handlers.screen?.({ notch: null, floating: false }));
    expect(stage.notch).toBeNull();
    act(() => handlers.screen?.({ notch, floating: false }));
    expect(stage.notch).toEqual(notch);
    act(() => handlers.screen?.({ notch: null }));
    expect(stage.notch).toBeNull();
  });

  it("tells how large the page is only where the island floats", async () => {
    // Windows' «Text size» makes the page larger by itself: the window must follow (review 2026-12-01).
    vi.stubGlobal("devicePixelRatio", 1.25);
    render(<Overlay />);
    await act(async () => {});
    act(() => handlers.screen?.({ notch: { width: 179, height: 32 }, floating: false }));
    act(() => void window.dispatchEvent(new Event("resize")));
    expect(overlayScale).not.toHaveBeenCalled();
    act(() => handlers.screen?.({ notch: null, floating: true }));
    expect(overlayScale).toHaveBeenLastCalledWith(1.25);
    vi.stubGlobal("devicePixelRatio", 1.5);
    act(() => void window.dispatchEvent(new Event("resize")));
    expect(overlayScale).toHaveBeenLastCalledWith(1.5);
    cleanup();
    overlayScale.mockClear();
    window.dispatchEvent(new Event("resize"));
    expect(overlayScale).not.toHaveBeenCalled();
    vi.unstubAllGlobals();
  });

  it("voice levels reach the Drop without redrawing the island", async () => {
    // 30 levels a second while recording: each redraw of the island tree kept ~8 KB in WebKit
    // (the island page grew 55 MB over 7000 levels and never gave it back).
    render(<Overlay />);
    await act(async () => {});
    const before = stage.renders;
    for (let i = 0; i < 100; i++) act(() => handlers.level?.(i % 2 ? 0.04 : 0.16));
    expect(stage.renders).toBe(before);
    expect(typeof stage.level).toBe("function");
    // The Drop reads the latest level (the last one sent was 0.04), scaled so normal speech reaches ~1.
    expect((stage.level as () => number)()).toBeCloseTo(Math.sqrt(0.04) * 2.2, 5);
  });
});
