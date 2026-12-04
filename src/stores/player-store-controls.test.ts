import { afterEach, describe, expect, test, vi } from "vite-plus/test";
import { createMockBackend } from "@/lib/backend/mock-backend";
import { createTauriBackend } from "@/lib/backend";
import { E2E_MOCK_DATA } from "@/mock/tauri-mock-data";
import { createTauriMock } from "@/mock/tauri-mock-impl";
import { createPlayerStore } from "./player-store";

vi.mock("@/lib/errors", () => ({ notifyError: vi.fn() }));
vi.mock("@/stores/library-store", () => ({
  useLibraryStore: { getState: () => ({ separationStatuses: {} }) },
}));
vi.mock("@/stores/queue-store", () => ({
  useQueueStore: {
    getState: () => ({
      addToQueue: vi.fn(),
      dequeue: vi.fn(() => null),
      pushToHistory: vi.fn(),
      popFromHistory: vi.fn(() => null),
      removeSongIds: vi.fn(),
    }),
  },
}));

const PREVIEW_SONG = "stream:demo-plugin:shared%3A%2Ftrack";

async function setup() {
  const { invoke } = createTauriMock({
    ...E2E_MOCK_DATA,
    multiStemSource: true,
  }).internals;
  await invoke("install_streaming_source", { sourceId: "demo-plugin" });
  await invoke("set_streaming_source_enabled", {
    sourceId: "demo-plugin",
    enabled: true,
  });
  const { playback } = createTauriBackend(invoke);
  const setStemVolume = vi.spyOn(playback, "setStemVolume");
  const backend = createMockBackend({ overrides: { playback } });
  const player = createPlayerStore(undefined, backend);
  return { player, store: player.store, setStemVolume };
}

describe("player store pitch, tempo and preview stem controls", () => {
  let dispose: (() => void) | undefined;
  afterEach(() => dispose?.());

  test("pitch and tempo replace the authoritative snapshot with clamped values", async () => {
    const { player, store } = await setup();
    dispose = player.dispose;
    await store.getState().playSong("song-a");

    await store.getState().setPitchSemitones(3);
    await store.getState().setTempoRate(1.25);
    expect(store.getState().snapshot?.pitch_semitones).toBe(3);
    expect(store.getState().snapshot?.tempo_rate).toBe(1.25);

    await store.getState().setPitchSemitones(9);
    await store.getState().setTempoRate(0.1);
    expect(store.getState().snapshot?.pitch_semitones).toBe(6);
    expect(store.getState().snapshot?.tempo_rate).toBe(0.5);
  });

  test("preview stem mute and volume are independent and never touch stem_volumes", async () => {
    const { player, store, setStemVolume } = await setup();
    dispose = player.dispose;
    await store.getState().playSong(PREVIEW_SONG);
    const before = store.getState().snapshot!;
    expect(before.preview_stems.map((s) => s.id)).toContain("lead1");

    await store.getState().setPreviewStemState("lead1", { muted: true });
    let lead = store
      .getState()
      .snapshot!.preview_stems.find((s) => s.id === "lead1")!;
    expect(lead).toMatchObject({ muted: true, volume: 1 });

    await store.getState().setPreviewStemState("lead1", { volume: 0.4 });
    lead = store
      .getState()
      .snapshot!.preview_stems.find((s) => s.id === "lead1")!;
    expect(lead).toMatchObject({ muted: true, volume: 0.4 });

    await store.getState().setPreviewStemState("lead1", { muted: false });
    lead = store
      .getState()
      .snapshot!.preview_stems.find((s) => s.id === "lead1")!;
    expect(lead).toMatchObject({ muted: false, volume: 0.4 });

    const ins = store
      .getState()
      .snapshot!.preview_stems.find((s) => s.id === "ins")!;
    expect(ins).toMatchObject({ muted: false, volume: 1 });
    expect(store.getState().snapshot!.stem_volumes).toEqual(
      before.stem_volumes,
    );
    expect(setStemVolume).not.toHaveBeenCalled();
  });

  test("playing a fresh song resets pitch and tempo", async () => {
    const { player, store } = await setup();
    dispose = player.dispose;
    await store.getState().playSong("song-a");
    await store.getState().setPitchSemitones(-4);
    await store.getState().setTempoRate(0.75);

    await store.getState().playNow("song-b");
    expect(store.getState().snapshot?.song_id).toBe("song-b");
    expect(store.getState().snapshot?.pitch_semitones).toBe(0);
    expect(store.getState().snapshot?.tempo_rate).toBe(1);
  });
});
