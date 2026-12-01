// @vitest-environment jsdom
import { afterEach, describe, expect, it } from "vitest";
import { cleanup, render } from "@testing-library/react";
import { FLOATING } from "../drop/islandMotion";
import { AgentEars } from "./AgentEars";

afterEach(cleanup);

const grid = (c: HTMLElement) =>
  [...c.querySelectorAll<HTMLElement>("[data-agent-ear-dot]")].map((d) => ({
    colour: d.getAttribute("data-agent-ear-dot"),
    // The middle of the 6 pt dot.
    at: [parseFloat(d.style.left) + 3, parseFloat(d.style.top) + 3],
    pulse: d.hasAttribute("data-pulse"),
  }));

describe("AgentEars on the floating island (Windows, variant B)", () => {
  it("draws the four colours 14 pt from the capsule's right edge", () => {
    // The capsule is 180 × 36 in the middle of the 420 base: x 120–300.
    const { container } = render(<AgentEars notch={FLOATING} dot="waiting" />);
    expect(grid(container)).toEqual([
      { colour: "working", at: [273, 13], pulse: false },
      { colour: "waiting", at: [283, 13], pulse: true },
      { colour: "done", at: [273, 23], pulse: false },
      { colour: "asking", at: [283, 23], pulse: false },
    ]);
  });

  it("draws the state dot on the Drop", () => {
    const { container } = render(<AgentEars notch={FLOATING} dot="done" />);
    const dot = container.querySelector<HTMLElement>("[data-agent-dot]")!;
    expect([dot.style.left, dot.style.top]).toEqual(["148px", "25px"]);
  });

  it("with nothing happening only the colours stay", () => {
    const { container } = render(<AgentEars notch={FLOATING} dot={null} />);
    expect(container.querySelector("[data-agent-dot]")).toBeNull();
    expect(grid(container).map((d) => d.pulse)).toEqual([false, false, false, false]);
  });

  it("without a notch on the Mac there is still no right ear", () => {
    const { container } = render(<AgentEars notch={null} dot="done" />);
    expect(grid(container)).toEqual([]);
    const dot = container.querySelector<HTMLElement>("[data-agent-dot]")!;
    expect([dot.style.left, dot.style.top]).toEqual(["217px", "23px"]);
  });
});
