// @vitest-environment jsdom

import { act } from "react";
import { createRoot } from "react-dom/client";
import { beforeEach, describe, expect, test, vi } from "vite-plus/test";
import { useLyricsStore } from "@/stores/lyrics-store";
import type { LyricLine } from "@/types/ipc";
vi.mock("react-i18next", async (importOriginal) => ({
  ...(await importOriginal<typeof import("react-i18next")>()),
  useTranslation: () => ({ t: (key: string) => key }),
}));

import { LyricSingerBadge } from "./LyricSingerBadge";

type Agent = NonNullable<LyricLine["agent"]>;

function line(agent: Agent | null): LyricLine {
  return {
    time_ms: 0,
    text: "x",
    words: null,
    bg_words: null,
    section: null,
    roman: null,
    agent,
  };
}

const v1: Agent = { id: "v1", label: null, slot: "Singer1" };
const v2: Agent = { id: "v2", label: null, slot: "Singer2" };
const both: Agent = { id: "v1v2", label: null, slot: "Group" };
const other: Agent = { id: "v3", label: null, slot: "Other" };

function render(target: LyricLine, all: LyricLine[]) {
  act(() => useLyricsStore.setState({ lines: all }));
  const host = document.createElement("div");
  const root = createRoot(host);
  act(() => root.render(<LyricSingerBadge line={target} />));
  const markup = host.innerHTML;
  act(() => root.unmount());
  return markup;
}

describe("LyricSingerBadge", () => {
  beforeEach(() => {
    (
      globalThis as typeof globalThis & { IS_REACT_ACT_ENVIRONMENT?: boolean }
    ).IS_REACT_ACT_ENVIRONMENT = true;
    useLyricsStore.setState({ lines: [] });
  });

  test("suppresses an unlabeled single-agent solo", () => {
    const solo = line(v1);
    expect(render(solo, [solo, line(v1)])).toBe("");
  });

  test("renders nothing without an agent", () => {
    const plain = line(null);
    expect(render(plain, [plain, line(v1), line(v2)])).toBe("");
  });

  test("shows localized Both for an unlabeled group-only duet", () => {
    const group = line({ ...both, id: "v1 v2" });
    expect(render(group, [group, line(group.agent!)])).toContain("lyrics.both");
  });

  test("falls back to localized slot text on a duet", () => {
    const lines = [line(v1), line(v2), line(both), line(other)];
    expect(render(lines[0], lines)).toContain("lyrics.singer1");
    expect(render(lines[1], lines)).toContain("lyrics.singer2");
    expect(render(lines[2], lines)).toContain("lyrics.both");
    expect(render(lines[3], lines)).toContain("lyrics.singer");
  });

  test("prefers the declared name and keeps it accessible", () => {
    const named = line({ ...v1, label: "Ada" });
    const markup = render(named, [named, line(v2)]);
    expect(markup).toContain("Ada");
    expect(markup).not.toContain("lyrics.singer1");
    expect(markup).toContain('data-singer-slot="Singer1"');
  });

  test("shows a declared name on a single-agent song", () => {
    const named = line({ ...v1, label: "Ada" });
    expect(render(named, [named])).toContain("Ada");
  });
});
