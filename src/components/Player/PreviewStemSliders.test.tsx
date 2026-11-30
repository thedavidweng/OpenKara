// @vitest-environment jsdom
import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, expect, test, vi } from "vite-plus/test";
import type { PreviewStemChannel } from "@/types/ipc";
import { PreviewStemSliders } from "./PreviewStemSliders";

const state = vi.hoisted(() => ({
  snapshot: {
    song_id: "stream:demo:duet",
    preview_stems: [] as PreviewStemChannel[],
  },
  setPreviewStemState: vi.fn(),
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
test("each channel is one row with mute, truncating name, slider, and level", () => {
  state.snapshot.preview_stems = [
    {
      id: "lead1",
      role: "lead_vocal",
      label: "An exceptionally long singer name that cannot fit",
      volume: 0.42,
      muted: true,
    },
  ] as PreviewStemChannel[];
  act(() => root.render(<PreviewStemSliders />));
  const row = host.querySelector<HTMLElement>("[data-preview-stem]")!;
  const [mute, name, slider, level] = Array.from(row.children);
  expect(mute.tagName).toBe("BUTTON");
  expect(mute.getAttribute("aria-label")).toBe(
    "stems.unmutestems.namedLeadVocalAn exceptionally long singer name that cannot fit",
  );
  expect(name.className).toContain("truncate");
  expect(name.getAttribute("title")).toBe(
    "stems.namedLeadVocalAn exceptionally long singer name that cannot fit",
  );
  expect(slider.getAttribute("aria-label")).toBe(name.getAttribute("title"));
  expect(slider.getAttribute("aria-valuetext")).toBe("42%");
  expect(level.textContent).toBe("42%");
  expect(level.getAttribute("aria-hidden")).toBe("true");
});
