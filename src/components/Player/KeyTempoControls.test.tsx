// @vitest-environment jsdom
import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, expect, test, vi } from "vite-plus/test";
import { KeyTempoControls } from "./KeyTempoControls";

const state = vi.hoisted(() => ({
  snapshot: {
    song_id: "stream:demo:duet" as string | null,
    pitch_semitones: 0,
    tempo_rate: 1,
  },
  setPitchSemitones: vi.fn(),
  setTempoRate: vi.fn(),
}));
vi.mock("@/stores/player-store", () => ({
  usePlayerStore: (select: (s: typeof state) => unknown) => select(state),
}));
vi.mock("react-i18next", () => ({
  useTranslation: () => ({
    t: (key: string, args?: { key?: string; tempo?: string }) =>
      args ? `${key}|${args.key}|${args.tempo}` : key,
  }),
}));
const host = document.createElement("div");
(
  globalThis as typeof globalThis & { IS_REACT_ACT_ENVIRONMENT: boolean }
).IS_REACT_ACT_ENVIRONMENT = true;
document.body.append(host);
let root = createRoot(host);
afterEach(() => {
  act(() => root.unmount());
  root = createRoot(host);
  vi.clearAllMocks();
});

const trigger = () =>
  host.querySelector<HTMLButtonElement>('[data-playback-action="key-tempo"]')!;
const button = (label: string) =>
  host.querySelector<HTMLButtonElement>(`[aria-label="${label}"]`)!;

function render(pitch: number, tempo: number, songId = "stream:demo:duet") {
  state.snapshot = {
    song_id: songId,
    pitch_semitones: pitch,
    tempo_rate: tempo,
  };
  act(() => root.render(<KeyTempoControls />));
}

test("trigger stays plain at defaults and names its state", () => {
  render(0, 1);
  expect(trigger().dataset.modified).toBeUndefined();
  expect(trigger().textContent).toBe("");
  expect(trigger().getAttribute("aria-label")).toBe(
    "player.keyTempoState|0 st|1.00×",
  );
  expect(trigger().getAttribute("aria-haspopup")).toBe("dialog");
  expect(trigger().getAttribute("aria-expanded")).toBe("false");
});

test.each([
  [2, 1, "+2"],
  [-3, 1, "\u22123"],
  [0, 1.05, "1.05×"],
  [1, 0.9, "+1 · 0.90×"],
])("pitch %i and tempo %f show %s on the trigger", (pitch, tempo, summary) => {
  render(pitch, tempo);
  expect(trigger().dataset.modified).toBe("true");
  expect(trigger().textContent).toBe(summary);
});

test("popover steps key and tempo within bounds and resets each one", () => {
  render(6, 0.5);
  act(() => trigger().click());
  expect(trigger().getAttribute("aria-expanded")).toBe("true");
  const dialog = host.querySelector('[role="dialog"]')!;
  expect(dialog.getAttribute("aria-label")).toBe("player.keyTempo");
  expect(dialog.textContent).toContain("+6 st");
  expect(dialog.textContent).toContain("0.50×");
  expect(button("player.raiseKey").getAttribute("aria-disabled")).toBe("true");
  expect(button("player.decreaseTempo").getAttribute("aria-disabled")).toBe(
    "true",
  );
  act(() => button("player.raiseKey").click());
  act(() => button("player.decreaseTempo").click());
  act(() => button("player.lowerKey").click());
  act(() => button("player.increaseTempo").click());
  act(() => button("player.resetKey").click());
  act(() => button("player.resetTempo").click());
  expect(state.setPitchSemitones.mock.calls).toEqual([[5], [0]]);
  expect(state.setTempoRate.mock.calls).toEqual([[0.55], [1]]);
});

test("resets are disabled at defaults and Escape returns focus", () => {
  render(0, 1);
  act(() => trigger().click());
  expect(button("player.resetKey").getAttribute("aria-disabled")).toBe("true");
  expect(button("player.resetTempo").getAttribute("aria-disabled")).toBe(
    "true",
  );
  expect(button("player.lowerKey").getAttribute("aria-disabled")).toBe("false");
  act(() => button("player.resetKey").click());
  expect(state.setPitchSemitones).not.toHaveBeenCalled();
  button("player.raiseKey").focus();
  act(() => {
    button("player.raiseKey").dispatchEvent(
      new KeyboardEvent("keydown", { key: "Escape", bubbles: true }),
    );
  });
  expect(host.querySelector('[role="dialog"]')).toBeNull();
  expect(document.activeElement).toBe(trigger());
});

test("video sources and empty playback disable the trigger", () => {
  render(0, 1, "yt:abc");
  expect(trigger().disabled).toBe(true);
  render(0, 1, "");
  expect(trigger().disabled).toBe(true);
});
