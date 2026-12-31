import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";

const css = readFileSync("src/app.css", "utf8");
const favicon = readFileSync("public/favicon.svg", "utf8");

/** The colour tokens of the light block and of the dark block, in that order. */
const [light, dark] = [...css.matchAll(/:root \{([^}]*)\}/g)].map(
  (block) =>
    new Map(
      [...(block[1] ?? "").matchAll(/--([a-z-]+): (#[0-9a-f]{6});/g)].map(
        (token) => [token[1], token[2]],
      ),
    ),
);

/** Relative luminance, as WCAG 2.2 defines it. */
function luminance(colour: string): number {
  const [r = 0, g = 0, b = 0] = [1, 3, 5].map((at) => {
    const value = parseInt(colour.slice(at, at + 2), 16) / 255;
    return value <= 0.04045 ? value / 12.92 : ((value + 0.055) / 1.055) ** 2.4;
  });
  return 0.2126 * r + 0.7152 * g + 0.0722 * b;
}

function contrast(one: string, other: string): number {
  const [low = 0, high = 0] = [luminance(one), luminance(other)].sort(
    (a, b) => a - b,
  );
  return (high + 0.05) / (low + 0.05);
}

describe.each([
  ["light", light],
  ["dark", dark],
])("%s palette", (_, tokens) => {
  const ratio = (one: string, other: string) => {
    const [a, b] = [tokens?.get(one), tokens?.get(other)];
    if (!a || !b) throw new Error(`missing token ${one} or ${other}`);
    return contrast(a, b);
  };

  // 4.5:1 for text (WCAG 1.4.3).
  it.each([
    ["text", "background"],
    ["muted", "background"],
    ["accent", "background"],
    ["danger", "background"],
    ["on-accent", "accent"],
  ])("%s is readable on %s", (one, other) => {
    expect(ratio(one, other)).toBeGreaterThanOrEqual(4.5);
  });

  // 3:1 for control edges, focus outlines and state marks (WCAG 1.4.11).
  it.each(["text", "muted", "accent", "danger"])(
    "%s marks stand out",
    (token) => {
      expect(ratio(token, "background")).toBeGreaterThanOrEqual(3);
    },
  );
});

it("gives the icon the light accent", () => {
  expect(favicon).toContain(`fill="${light?.get("accent")}"`);
});
