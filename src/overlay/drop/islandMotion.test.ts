import { describe, expect, it } from "vitest";
import { agentBox, agentDropCentre, clip, contentTarget, dropTarget, FLOATING, foldedBox, ISLAND_BOX, leaveTarget, restBox, restDropOffset, shapeTarget, timerTarget, WINDOW_BOX } from "./islandMotion";

const notch = { width: 185, height: 32 };
/** The same string with every number replaced: Motion only interpolates matching templates. */
const template = (s: string) => s.replace(/-?\d+(\.\d+)?(e-?\d+)?/g, "#");
type T = { transition: { type?: string; duration?: number; ease?: number[]; bounce?: number } };

describe("agent island (the user's mockup 2026-11-09, asked for again 2026-11-10)", () => {
  it("opens at once and quickly (the user 2026-11-10: no waiting on hover)", () => {
    const shape = shapeTarget("agent", notch, false, false, 150) as unknown as T;
    expect(shape.transition.duration).toBeLessThanOrEqual(0.3);
    expect(shape.transition.bounce).toBe(0);
    const drop = dropTarget("agent", notch, false, false, 150) as unknown as T;
    expect(drop.transition.duration).toBeLessThanOrEqual(0.3);
    const content = contentTarget("agent") as unknown as { transition: { delay: number; duration: number } };
    expect(content.transition.delay).toBeLessThanOrEqual(0.08);
    // The dictation island keeps its own, approved timing.
    expect((shapeTarget("open", notch, false, false) as unknown as T).transition.duration).toBe(0.5);
  });

  it("is as wide as the draft window and as tall as its content", () => {
    expect(agentBox(150)).toEqual({ w: 420, h: 150, r: 30 });
    // Never taller than the window it is cut from.
    expect(agentBox(400).h).toBe(206);
  });

  it("the big Drop sits on the left, beside the notch and below its top", () => {
    const c = agentDropCentre(notch);
    // 44 pt Drop: its left edge 24 pt from the island's edge, far left of the notch (117.5…302.5).
    expect(c.x).toBe(24 + 22);
    expect(c.x + 22).toBeLessThan(210 - notch.width / 2);
    expect(c.y - 22).toBeGreaterThanOrEqual(notch.height + 12);
    const t = dropTarget("agent", notch, false, false, 150).transform;
    expect(template(t)).toBe(template(dropTarget("open", notch, false, false).transform));
    expect(shapeTarget("agent", notch, false, false, 150).clipPath).toBe(clip(agentBox(150)));
    expect(contentTarget("agent").opacity).toBe(1);
  });
});

describe("floating island (Windows, variant B: spec 2026-12-01 §4.1)", () => {
  it("rests as a 180 × 36 capsule, round on every side", () => {
    expect(clip(restBox(FLOATING))).toBe("inset(0px 120px 170px 120px round 18px 18px 18px 18px)");
    expect(restDropOffset(FLOATING)).toEqual({ x: 141 - 164, y: 18 - 61, scale: 26 / 48 });
  });

  it("opens 420 wide with all corners round", () => {
    expect(clip(agentBox(112, FLOATING))).toBe("inset(0px 0px 94px 0px round 30px 30px 30px 30px)");
    expect(agentBox(400, FLOATING).h).toBe(206);
    expect(agentDropCentre(FLOATING)).toEqual({ x: 46, y: 38 });
    expect(shapeTarget("agent", FLOATING, false, false, 112).clipPath).toBe(clip(agentBox(112, FLOATING)));
    expect(shapeTarget("rest", FLOATING, false, false).clipPath).toBe(clip(restBox(FLOATING)));
  });

  it("folds into the middle of its top edge", () => {
    expect(foldedBox(FLOATING)).toEqual({ w: 36, h: 0, r: 0, top: 0 });
    expect(shapeTarget("folded", FLOATING, false, false).clipPath).toBe("inset(0px 192px 206px 192px round 0px 0px 0px 0px)");
    expect(dropTarget("folded", FLOATING, false, false).opacity).toBe(0);
  });

  it("every shape uses one clip template and every Drop place one transform template", () => {
    const views = ["rest", "folded", "agent"] as const;
    const clips = [FLOATING, notch, null].flatMap((n) => views.map((v) => shapeTarget(v, n, false, false, 112).clipPath));
    for (const c of clips) expect(template(c)).toBe(template(clips[0]));
    const drops = [FLOATING, notch].flatMap((n) => views.map((v) => dropTarget(v, n, false, false, 112).transform));
    for (const d of drops) expect(template(d)).toBe(template(drops[0]));
  });

  it("moves with the same springs, and in one short step with reduced motion", () => {
    for (const v of ["rest", "agent", "folded"] as const) {
      const own = (shapeTarget(v, FLOATING, false, false, 112) as T).transition;
      expect(own).toEqual((shapeTarget(v, notch, false, false, 112) as T).transition);
      expect((shapeTarget(v, FLOATING, false, true, 112) as T).transition).toEqual({ duration: 0.15 });
    }
  });

  it("the Mac's shapes stay the same strings", () => {
    expect(clip(agentBox(112, { width: 179, height: 32 }))).toBe("inset(0px 0px 94px 0px round 0px 0px 30px 30px)");
    expect(clip(agentBox(112, null))).toBe("inset(0px 0px 94px 0px round 0px 0px 30px 30px)");
    expect(clip(restBox({ width: 179, height: 32 }))).toBe("inset(0px 84.5px 174px 84.5px round 0px 0px 8px 8px)");
    expect(clip(foldedBox({ width: 179, height: 32 }))).toBe("inset(0px 120.5px 174px 120.5px round 0px 0px 8px 8px)");
    expect(clip(restBox(null))).toBe("inset(0px 192px 174px 192px round 0px 0px 8px 8px)");
    expect(clip(foldedBox(null))).toBe("inset(0px 192px 206px 192px round 0px 0px 0px 0px)");
  });
});

describe("island geometry", () => {
  it("ears are the notch widened by 36 pt each side, as tall as the notch", () => {
    expect(restBox(notch)).toEqual({ w: 257, h: 32, r: 8 });
  });

  it("without a notch the rest is a small plate", () => {
    expect(restBox(null)).toEqual({ w: 36, h: 32, r: 8 });
  });

  it("folds into the notch, or into nothing at the top edge", () => {
    expect(foldedBox(notch)).toEqual({ w: 185, h: 32, r: 8 });
    expect(foldedBox(null)).toEqual({ w: 36, h: 0, r: 0 });
    expect(ISLAND_BOX).toEqual({ w: 360, h: 104, r: 40 });
  });

  it("the Drop sits in the left ear, 5 pt clear of the notch", () => {
    const o = restDropOffset(notch);
    // Island place of the Drop: centre (134, 61). Ear centre: 180 − 92.5 − 18 = 69.5, y = 16.
    expect(o.x).toBeCloseTo(-64.5, 5);
    expect(o.y).toBeCloseTo(-45, 5);
    expect(o.scale).toBeCloseTo(26 / 48, 5);
    const centre = 134 + o.x;
    const half = 13;
    expect(centre - half).toBeGreaterThanOrEqual(180 - 92.5 - 36);
    expect(centre + half).toBeLessThanOrEqual(180 - 92.5 - 5 + 1e-9);
  });

  it("without a notch the Drop sits in the middle of the plate", () => {
    expect(restDropOffset(null)).toEqual({ x: 46, y: -45, scale: 26 / 48 });
  });

  it("every shape uses one clip template", () => {
    const all = [notch, null].flatMap((n) => [clip(restBox(n)), clip(foldedBox(n)), clip(ISLAND_BOX)]);
    for (const c of all) expect(template(c)).toBe(template(all[0]));
    expect(clip(ISLAND_BOX)).toBe("inset(0px 30px 102px 30px round 0px 0px 40px 40px)");
    expect(template(clip(WINDOW_BOX))).toBe(template(all[0]));
  });

  it("the draft window is the whole 420 × 206 base", () => {
    expect(WINDOW_BOX).toEqual({ w: 420, h: 206, r: 30 });
    expect(clip(WINDOW_BOX)).toBe("inset(0px 0px 0px 0px round 0px 0px 30px 30px)");
  });

  it("in the window the Drop sits in the left wing: centre (37, 43), 26 pt", () => {
    // Island place of the Drop in the 420 base: centre (164, 61).
    expect(dropTarget("window", notch, false, false).transform).toBe("translate(-127px, -18px) scale(0.541667)");
    expect(dropTarget("window", notch, false, false).opacity).toBe(1);
  });

  it("in the window the timer shrinks to 13 pt with its right edge 24 pt from the window's", () => {
    expect(timerTarget("open").transform).toBe("translate(0px, 0px) scale(1)");
    // Slot left in the base: 164 + 24 + 44 = 232, 48 wide; 13/21 of it ends at 420 − 24 = 396.
    expect(timerTarget("window").transform).toBe("translate(134.2857px, -18px) scale(0.619048)");
    expect(template(timerTarget("window").transform)).toBe(template(timerTarget("open").transform));
  });

  it("the field and the timer leave together: fade, rise 10, shrink to 0.96, blur 2, 0.3 s", () => {
    expect(leaveTarget).toMatchObject({ opacity: 0, y: -10, scale: 0.96, filter: "blur(2px)" });
    expect((leaveTarget as T).transition.duration).toBe(0.3);
  });

  it("every Drop place uses one transform template", () => {
    const all = (["open", "window", "rest", "folded"] as const).flatMap((v) => [notch, null].map((n) => dropTarget(v, n, false, false).transform));
    for (const t of all) expect(template(t)).toBe(template(all[0]));
    expect(dropTarget("open", notch, false, false).transform).toBe("translate(0px, 0px) scale(1)");
  });
});

describe("island motion", () => {
  it("grows with a spring without overshoot", () => {
    const t = (shapeTarget("open", notch, false, false) as T).transition;
    expect(t.type).toBe("spring");
    expect(t.bounce).toBe(0);
  });

  it("folds into the ears slowly and evenly; Esc is quicker", () => {
    const t = (shapeTarget("rest", notch, false, false) as T).transition;
    expect([t.type, t.duration, t.ease]).toEqual(["tween", 0.6, [0.4, 0, 0.2, 1]]);
    expect((shapeTarget("rest", notch, true, false) as T).transition.duration).toBe(0.35);
  });

  it("the Drop flies with the island", () => {
    expect((dropTarget("open", notch, false, false) as T).transition).toEqual((shapeTarget("open", notch, false, false) as T).transition);
    expect((dropTarget("rest", notch, false, false) as T).transition).toEqual((shapeTarget("rest", notch, false, false) as T).transition);
  });

  it("reduced motion changes shape in a short fade-length step", () => {
    expect((shapeTarget("rest", notch, false, true) as T).transition).toEqual({ duration: 0.15 });
  });

  it("the timer shows only on the open island and fades out with the fold, not before it", () => {
    expect(contentTarget("open").opacity).toBe(1);
    expect(contentTarget("rest").opacity).toBe(0);
    const d = (contentTarget("rest") as T).transition.duration!;
    // A 0.12 s fade made the whole pill look like it vanished at once on a dark desktop.
    expect(d).toBeGreaterThanOrEqual(0.45);
    expect(d).toBeLessThanOrEqual(0.6);
  });
});
