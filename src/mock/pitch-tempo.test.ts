import { describe, expect, test } from "vite-plus/test";
import { createPlaybackCommands } from "@/lib/tauri/playback";
import { E2E_MOCK_DATA } from "./tauri-mock-data";
import { createTauriMock } from "./tauri-mock-impl";

describe("mock pitch and tempo commands", () => {
  test("clamp inputs and reset on a new track", async () => {
    const playback = createPlaybackCommands(
      createTauriMock(E2E_MOCK_DATA).internals.invoke,
    );
    await playback.play("song-a");
    expect((await playback.setPitchSemitones(9)).pitch_semitones).toBe(6);
    expect((await playback.setPitchSemitones(-9)).pitch_semitones).toBe(-6);
    expect((await playback.setTempoRate(0.1)).tempo_rate).toBe(0.5);
    expect((await playback.setTempoRate(2)).tempo_rate).toBe(1.5);
    expect((await playback.setTempoRate(Number.NaN)).tempo_rate).toBe(1);
    await playback.setTempoRate(0.75);

    const next = await playback.play("song-b");
    expect(next.pitch_semitones).toBe(0);
    expect(next.tempo_rate).toBe(1);
  });
});
