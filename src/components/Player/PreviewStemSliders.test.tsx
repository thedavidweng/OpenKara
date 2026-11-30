// @vitest-environment jsdom
import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, expect, test, vi } from "vite-plus/test";
import type { PreviewStemChannel } from "@/types/ipc";
import { PreviewStemSliders } from "./PreviewStemSliders";
import { PitchTempoControls } from "./PitchTempoControls";

const state = vi.hoisted(() => ({
  snapshot: {
    song_id: "stream:demo:duet",
    pitch_semitones: 0,
    tempo_rate: 1,
    preview_stems: [] as PreviewStemChannel[],
  },
  setPreviewStemState: vi.fn(),
  setPitchSemitones: vi.fn(),
  setTempoRate: vi.fn(),
}));
vi.mock("@/stores/player-store", () => ({
  usePlayerStore: (select: (s: typeof state) => unknown) => select(state),
}));
vi.mock("react-i18next", () => ({
  useTranslation: () => ({
    t: (key: string, args?: { name?: string; stem?: string }) =>
      `${key}${args?.name ?? args?.stem ?? ""}`,
  }),
}));
vi.mock("@/components/Overlay/Tooltip", () => ({
  Tooltip: ({ children }: { children: React.ReactNode }) => children,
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
test.each([0, 2, 3, 4])(
  "renders exactly %i preview channels without separation",
  (count) => {
    state.snapshot.preview_stems = [
      {
        id: "ins",
        role: "accompaniment",
        label: null,
        volume: 1,
        muted: false,
      },
      {
        id: "lead1",
        role: "lead_vocal",
        label: "Alex",
        volume: 0.7,
        muted: true,
      },
      { id: "bv", role: "backing_vocal", label: null, volume: 1, muted: false },
      {
        id: "lead2",
        role: "lead_vocal",
        label: "Sam",
        volume: 1,
        muted: false,
      },
    ].slice(0, count) as PreviewStemChannel[];
    act(() => root.render(<PreviewStemSliders />));
    expect(host.querySelectorAll('input[type="range"]')).toHaveLength(count);
    expect(host.querySelectorAll("button")).toHaveLength(count);
    if (count) {
      const buttons = host.querySelectorAll("button");
      act(() => buttons[1].click());
      expect(state.setPreviewStemState).toHaveBeenCalledWith("lead1", {
        muted: false,
      });
      expect(buttons[1].getAttribute("aria-pressed")).toBe("true");
      expect(host.textContent).toContain("70%");
      const input = host.querySelector("input")!;
      expect(input.min).toBe("0");
      expect(input.max).toBe("100");
    }
  },
);
test("pitch and tempo have bounded steppers, signed values, and independent resets", () => {
  state.snapshot.pitch_semitones = 6;
  state.snapshot.tempo_rate = 0.5;
  act(() => root.render(<PitchTempoControls />));
  expect(host.textContent).toContain("+6 st");
  expect(host.textContent).toContain("0.50x");
  const button = (label: string) =>
    host.querySelector<HTMLButtonElement>(`[aria-label="${label}"]`)!;
  expect(button("player.increasePitch").disabled).toBe(true);
  expect(button("player.decreaseTempo").disabled).toBe(true);
  act(() => button("player.resetPitch").click());
  act(() => button("player.resetTempo").click());
  act(() => button("player.decreasePitch").click());
  act(() => button("player.increaseTempo").click());
  expect(state.setPitchSemitones.mock.calls).toEqual([[0], [5]]);
  expect(state.setTempoRate.mock.calls).toEqual([[1], [0.55]]);
});
