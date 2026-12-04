import { describe, expect, test } from "vite-plus/test";
import { createLyricsCommands } from "@/lib/tauri/lyrics";
import { createPlaybackCommands } from "@/lib/tauri/playback";
import type { LyricLine } from "@/types/ipc";
import { E2E_MOCK_DATA } from "./tauri-mock-data";
import { createTauriMock } from "./tauri-mock-impl";

describe("mock lyrics IPC contract", () => {
  test("preserves singer identity alongside word timing, backing vocals, and romanization", async () => {
    const line: LyricLine = {
      time_ms: 1000,
      text: "Hello",
      words: [{ time_ms: 1000, end_ms: 2000, text: "Hello", roman: "hello" }],
      bg_words: [{ time_ms: 1500, end_ms: 2000, text: "Oh" }],
      section: "chorus",
      roman: "hello",
      agent: { id: "v1 v2", label: "Alex / Sam", slot: "Group" },
    };
    const mock = createTauriMock(E2E_MOCK_DATA);
    const backend = createLyricsCommands(mock.internals.invoke);
    mock.helpers.setMockLyrics({
      raw_lrc: "",
      lines: [line],
      offset_ms: 0,
      source: "manual_ttml",
    });
    const lyrics = await backend.fetchLyrics("song-a");
    expect(lyrics.lines).toEqual([line]);
    mock.helpers.setMockLyrics({
      raw_lrc: "",
      lines: [{ ...line, agent: undefined }],
      offset_ms: 0,
      source: "manual",
    });
    expect(
      (await backend.fetchLyrics("song-a")).lines[0].agent,
    ).toBeUndefined();
  });

  test("unknown preview stem uses the backend CommandError shape", async () => {
    const mock = createTauriMock(E2E_MOCK_DATA);
    const playback = createPlaybackCommands(mock.internals.invoke);
    await expect(
      playback.setPreviewStemState("missing", { volume: 0.5, muted: false }),
    ).rejects.toMatchObject({
      code: "invalid_playback_state",
      retryable: false,
      fallback: "keep_current_state",
    });
  });
});
