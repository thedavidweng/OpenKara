import { describe, expect, test, vi } from "vite-plus/test";
import type {
  PlaybackStateSnapshot,
  SeparationStatusSnapshot,
} from "@/types/ipc";
import {
  isOnlinePreviewQueueId,
  onlinePreviewQueueId,
  onlinePreviewReference,
  createPlaybackSession,
  type PlaybackSessionDeps,
  type PlaybackTransport,
  type PlaybackQueueOps,
} from "./session";
import {
  shouldEnqueueInsteadOfReplacingCurrentSong,
  shouldLoadSeparatedStems,
} from "./session-policies";

function snapshot(
  overrides: Partial<PlaybackStateSnapshot> = {},
): PlaybackStateSnapshot {
  return {
    song_id: null,
    transport_generation: 0,
    state: "idle",
    is_playing: false,
    position_ms: 0,
    duration_ms: null,
    buffered_ms: 0,
    volume: 1,
    stem_volumes: { vocals: 1, drums: 1, bass: 1, other: 1 },
    has_stems: false,
    stem_mode: null,
    preview_stems: [],
    pitch_semitones: 0,
    tempo_rate: 1,
    ...overrides,
  };
}

function completedSeparation(
  overrides: Partial<SeparationStatusSnapshot> = {},
): SeparationStatusSnapshot {
  return {
    song_id: "song-1",
    state: "completed",
    percent: 100,
    cache_hit: true,
    vocals_path: "vocals.ogg",
    accomp_path: "accomp.ogg",
    drums_path: null,
    bass_path: null,
    other_path: null,
    model_variant: "htdemucs",
    error: null,
    ...overrides,
  };
}

function mockDeps(
  overrides: {
    transport?: Partial<PlaybackTransport>;
    queue?: Partial<PlaybackQueueOps>;
    getSeparationStatus?: PlaybackSessionDeps["getSeparationStatus"];
    onClockChange?: PlaybackSessionDeps["onClockChange"];
    nowMs?: () => number;
  } = {},
): PlaybackSessionDeps {
  return {
    transport: {
      play: vi
        .fn()
        .mockResolvedValue(snapshot({ song_id: "song-1", is_playing: true })),
      resume: vi.fn().mockResolvedValue(snapshot({ is_playing: true })),
      pause: vi.fn().mockResolvedValue(snapshot({ is_playing: false })),
      seek: vi.fn().mockResolvedValue(snapshot({ position_ms: 0 })),
      setVolume: vi.fn().mockResolvedValue(snapshot({ volume: 1 })),
      setStemVolume: vi.fn().mockResolvedValue(snapshot()),
      loadStems: vi
        .fn()
        .mockResolvedValue(
          snapshot({ song_id: "song-1", is_playing: true, has_stems: true }),
        ),
      getPlaybackState: vi.fn().mockResolvedValue(snapshot()),
      ...overrides.transport,
    },
    queue: {
      addToQueue: vi.fn(),
      dequeue: vi.fn().mockReturnValue(null),
      pushToHistory: vi.fn(),
      popFromHistory: vi.fn().mockReturnValue(null),
      removeSongIds: vi.fn(),
      ...overrides.queue,
    },
    getSeparationStatus: overrides.getSeparationStatus ?? (() => undefined),
    onClockChange: overrides.onClockChange ?? vi.fn(),
    nowMs: overrides.nowMs ?? (() => 1000),
  };
}

describe("shouldEnqueueInsteadOfReplacingCurrentSong", () => {
  test("queues when another song is playing", () => {
    expect(
      shouldEnqueueInsteadOfReplacingCurrentSong(
        snapshot({ song_id: "current", is_playing: true }),
        "next-song",
      ),
    ).toBe(true);
  });

  test("queues when another song is paused", () => {
    expect(
      shouldEnqueueInsteadOfReplacingCurrentSong(
        snapshot({ song_id: "current", is_playing: false }),
        "next-song",
      ),
    ).toBe(true);
  });

  test("does not queue when no song loaded", () => {
    expect(shouldEnqueueInsteadOfReplacingCurrentSong(null, "next-song")).toBe(
      false,
    );
  });

  test("does not queue when replaying current song", () => {
    expect(
      shouldEnqueueInsteadOfReplacingCurrentSong(
        snapshot({ song_id: "current", is_playing: true }),
        "current",
      ),
    ).toBe(false);
  });

  test("does not queue when snapshot has null song_id", () => {
    expect(
      shouldEnqueueInsteadOfReplacingCurrentSong(
        snapshot({ song_id: null }),
        "any-song",
      ),
    ).toBe(false);
  });
});

describe("shouldLoadSeparatedStems", () => {
  test("loads when separation completed and stems not loaded", () => {
    expect(
      shouldLoadSeparatedStems(
        snapshot({ has_stems: false }),
        completedSeparation(),
      ),
    ).toBe(true);
  });

  test("skips when stems already loaded", () => {
    expect(
      shouldLoadSeparatedStems(
        snapshot({ has_stems: true }),
        completedSeparation(),
      ),
    ).toBe(false);
  });

  test("skips while loading", () => {
    expect(
      shouldLoadSeparatedStems(
        snapshot({ state: "loading", has_stems: false }),
        completedSeparation(),
      ),
    ).toBe(false);
  });

  test("skips when separation not completed", () => {
    expect(
      shouldLoadSeparatedStems(
        snapshot({ has_stems: false }),
        completedSeparation({ state: "running" }),
      ),
    ).toBe(false);
  });
});

describe("createPlaybackSession", () => {
  describe("play", () => {
    test("queues when another song is currently loaded", async () => {
      const deps = mockDeps();
      const session = createPlaybackSession(deps);
      session.applySnapshot(snapshot({ song_id: "current" }));

      await session.play("next-song");

      expect(deps.queue.addToQueue).toHaveBeenCalledWith("next-song");
      expect(deps.transport.play).not.toHaveBeenCalled();
    });

    test("pushes current song to history and replays it when same song requested", async () => {
      const deps = mockDeps({
        transport: {
          play: vi
            .fn()
            .mockResolvedValue(
              snapshot({ song_id: "old-song", is_playing: true }),
            ),
        },
      });
      const session = createPlaybackSession(deps);
      session.applySnapshot(
        snapshot({ song_id: "old-song", is_playing: false }),
      );

      await session.play("old-song");

      expect(deps.queue.pushToHistory).toHaveBeenCalledWith("old-song");
      expect(deps.transport.play).toHaveBeenCalledWith("old-song");
      expect(deps.onClockChange).toHaveBeenCalled();
    });

    test("plays directly when no song is loaded", async () => {
      const deps = mockDeps({
        transport: {
          play: vi
            .fn()
            .mockResolvedValue(
              snapshot({ song_id: "first-song", is_playing: true }),
            ),
        },
      });
      const session = createPlaybackSession(deps);

      await session.play("first-song");

      expect(deps.queue.addToQueue).not.toHaveBeenCalled();
      expect(deps.queue.pushToHistory).not.toHaveBeenCalled();
      expect(deps.transport.play).toHaveBeenCalledWith("first-song");
    });
  });

  describe("playNow", () => {
    test("pushes current song to history and plays immediately", async () => {
      const deps = mockDeps({
        transport: {
          play: vi
            .fn()
            .mockResolvedValue(
              snapshot({ song_id: "new-song", is_playing: true }),
            ),
        },
      });
      const session = createPlaybackSession(deps);
      session.applySnapshot(snapshot({ song_id: "current" }));

      await session.playNow("new-song");

      expect(deps.queue.pushToHistory).toHaveBeenCalledWith("current");
      expect(deps.transport.play).toHaveBeenCalledWith("new-song");
      expect(deps.queue.addToQueue).not.toHaveBeenCalled();
    });

    test("plays even when same song (replay)", async () => {
      const deps = mockDeps({
        transport: {
          play: vi
            .fn()
            .mockResolvedValue(
              snapshot({ song_id: "same-song", is_playing: true }),
            ),
        },
      });
      const session = createPlaybackSession(deps);
      session.applySnapshot(snapshot({ song_id: "same-song" }));

      await session.playNow("same-song");

      expect(deps.queue.pushToHistory).toHaveBeenCalledWith("same-song");
      expect(deps.transport.play).toHaveBeenCalledWith("same-song");
    });
  });

  describe("onEnded", () => {
    test("dequeues and plays next song", async () => {
      const deps = mockDeps({
        queue: {
          dequeue: vi.fn().mockReturnValue("next-song"),
        },
        transport: {
          play: vi
            .fn()
            .mockResolvedValue(
              snapshot({ song_id: "next-song", is_playing: true }),
            ),
        },
      });
      const session = createPlaybackSession(deps);
      session.applySnapshot(snapshot({ song_id: "ended-song" }));

      await session.onEnded("ended-song");

      expect(deps.queue.dequeue).toHaveBeenCalled();
      expect(deps.queue.pushToHistory).toHaveBeenCalledWith("ended-song");
      expect(deps.transport.play).toHaveBeenCalledWith("next-song");
    });

    test("ignores when ended song does not match current", async () => {
      const deps = mockDeps();
      const session = createPlaybackSession(deps);
      session.applySnapshot(snapshot({ song_id: "different-song" }));

      await session.onEnded("ended-song");

      expect(deps.queue.dequeue).not.toHaveBeenCalled();
    });

    test("does nothing when queue is empty", async () => {
      const deps = mockDeps();
      const session = createPlaybackSession(deps);
      session.applySnapshot(snapshot({ song_id: "ended-song" }));

      await session.onEnded("ended-song");

      expect(deps.queue.pushToHistory).not.toHaveBeenCalled();
      expect(deps.transport.play).not.toHaveBeenCalled();
    });
  });

  describe("onTrackTransitioned", () => {
    test("reconciles queue when clock holds from-song", () => {
      const deps = mockDeps();
      const session = createPlaybackSession(deps);
      session.applySnapshot(snapshot({ song_id: "old-song" }));

      session.onTrackTransitioned("old-song", "new-song");

      expect(deps.queue.pushToHistory).toHaveBeenCalledWith("old-song");
      expect(deps.queue.removeSongIds).toHaveBeenCalledWith([
        "old-song",
        "new-song",
      ]);
    });

    test("reconciles queue when clock already holds to-song", () => {
      // The position event may have arrived first and updated the clock.
      const deps = mockDeps();
      const session = createPlaybackSession(deps);
      session.applySnapshot(snapshot({ song_id: "new-song" }));

      session.onTrackTransitioned("old-song", "new-song");

      expect(deps.queue.pushToHistory).toHaveBeenCalledWith("old-song");
      expect(deps.queue.removeSongIds).toHaveBeenCalledWith([
        "old-song",
        "new-song",
      ]);
    });

    test("ignores stale transition when clock holds a different song", () => {
      const deps = mockDeps();
      const session = createPlaybackSession(deps);
      session.applySnapshot(snapshot({ song_id: "user-picked-song" }));

      session.onTrackTransitioned("old-song", "new-song");

      expect(deps.queue.pushToHistory).not.toHaveBeenCalled();
      expect(deps.queue.removeSongIds).not.toHaveBeenCalled();
    });
  });

  describe("skipForward", () => {
    test("dequeues next and pushes current to history", async () => {
      const deps = mockDeps({
        queue: {
          dequeue: vi.fn().mockReturnValue("next-song"),
        },
        transport: {
          play: vi
            .fn()
            .mockResolvedValue(
              snapshot({ song_id: "next-song", is_playing: true }),
            ),
        },
      });
      const session = createPlaybackSession(deps);
      session.applySnapshot(snapshot({ song_id: "current" }));

      await session.skipForward();

      expect(deps.queue.pushToHistory).toHaveBeenCalledWith("current");
      expect(deps.transport.play).toHaveBeenCalledWith("next-song");
    });

    test("does nothing when queue is empty", async () => {
      const deps = mockDeps();
      const session = createPlaybackSession(deps);
      session.applySnapshot(snapshot({ song_id: "current" }));

      await session.skipForward();

      expect(deps.queue.pushToHistory).not.toHaveBeenCalled();
      expect(deps.transport.play).not.toHaveBeenCalled();
    });
  });

  describe("skipBack", () => {
    test("pops from history and plays previous song", async () => {
      const deps = mockDeps({
        queue: {
          popFromHistory: vi.fn().mockReturnValue("previous-song"),
        },
        transport: {
          play: vi
            .fn()
            .mockResolvedValue(
              snapshot({ song_id: "previous-song", is_playing: true }),
            ),
        },
      });
      const session = createPlaybackSession(deps);
      session.applySnapshot(snapshot({ song_id: "current" }));

      await session.skipBack();

      expect(deps.queue.popFromHistory).toHaveBeenCalled();
      expect(deps.transport.play).toHaveBeenCalledWith("previous-song");
      expect(deps.transport.seek).not.toHaveBeenCalled();
    });

    test("seeks to 0 when history is empty", async () => {
      const deps = mockDeps();
      const session = createPlaybackSession(deps);
      session.applySnapshot(snapshot({ song_id: "current" }));

      await session.skipBack();

      expect(deps.transport.seek).toHaveBeenCalledWith(0);
      expect(deps.onClockChange).toHaveBeenCalled();
      expect(deps.transport.play).not.toHaveBeenCalled();
    });

    test("does nothing when no song loaded", async () => {
      const deps = mockDeps();
      const session = createPlaybackSession(deps);

      await session.skipBack();

      expect(deps.queue.popFromHistory).not.toHaveBeenCalled();
      expect(deps.transport.seek).not.toHaveBeenCalled();
    });
  });

  describe("seek", () => {
    test("returns false when no song is loaded", async () => {
      const deps = mockDeps();
      const session = createPlaybackSession(deps);

      await expect(session.seek(1500)).resolves.toBe(false);
      expect(deps.transport.seek).not.toHaveBeenCalled();
    });

    test("returns true after applying the authoritative target", async () => {
      const deps = mockDeps({
        transport: {
          seek: vi.fn().mockResolvedValue(
            snapshot({
              song_id: "song-1",
              transport_generation: 2,
              position_ms: 15_000,
            }),
          ),
        },
      });
      const session = createPlaybackSession(deps);
      session.applySnapshot(
        snapshot({ song_id: "song-1", transport_generation: 1 }),
      );

      await expect(session.seek(15_000)).resolves.toBe(true);
      expect(session.getPositionClock().positionMs).toBe(15_000);
    });

    test("returns false when a stale seek response is rejected", async () => {
      const deps = mockDeps({
        transport: {
          seek: vi.fn().mockResolvedValue(
            snapshot({
              song_id: "song-1",
              transport_generation: 1,
              position_ms: 15_000,
            }),
          ),
        },
      });
      const session = createPlaybackSession(deps);
      session.applySnapshot(
        snapshot({ song_id: "song-1", transport_generation: 2 }),
      );

      await expect(session.seek(15_000)).resolves.toBe(false);
      expect(session.getPositionClock().positionMs).toBe(0);
    });

    test("does not let a late buffering response overwrite a newer same-generation playing event", async () => {
      let resolveSeek!: (value: PlaybackStateSnapshot) => void;
      const seekResponse = new Promise<PlaybackStateSnapshot>((resolve) => {
        resolveSeek = resolve;
      });
      let now = 1000;
      const deps = mockDeps({
        nowMs: () => now,
        transport: {
          seek: vi.fn().mockReturnValue(seekResponse),
        },
      });
      const session = createPlaybackSession(deps);
      session.applySnapshot(
        snapshot({
          song_id: "song-1",
          transport_generation: 1,
          state: "playing",
          is_playing: true,
          position_ms: 1000,
        }),
      );

      const pending = session.seek(15_000);

      now = 1100;
      session.applyPosition({
        ms: 15_000,
        transport_generation: 2,
        snapshot: snapshot({
          song_id: "song-1",
          transport_generation: 2,
          state: "buffering",
          is_playing: true,
          position_ms: 15_000,
        }),
      });
      now = 1200;
      session.applyPosition({
        ms: 15_050,
        transport_generation: 2,
        snapshot: snapshot({
          song_id: "song-1",
          transport_generation: 2,
          state: "playing",
          is_playing: true,
          position_ms: 15_050,
        }),
      });

      // The older command response arrives last with the same generation.
      resolveSeek(
        snapshot({
          song_id: "song-1",
          transport_generation: 2,
          state: "buffering",
          is_playing: true,
          position_ms: 15_000,
        }),
      );

      await expect(pending).resolves.toBe(true);
      expect(session.getPositionClock()).toMatchObject({
        positionMs: 15_050,
        playingSinceMs: 1200,
        snapshot: {
          transport_generation: 2,
          state: "playing",
          position_ms: 15_050,
        },
      });
    });
  });
});

describe("volume updates ignore stale transport generations", () => {
  test("setVolume does not publish when the response is stale", async () => {
    const onClockChange = vi.fn();
    const deps = mockDeps({
      onClockChange,
      transport: {
        play: vi.fn().mockResolvedValue(
          snapshot({
            song_id: "song-1",
            is_playing: true,
            transport_generation: 2,
          }),
        ),
        setVolume: vi.fn().mockResolvedValue(
          snapshot({
            song_id: "song-1",
            volume: 0.5,
            transport_generation: 1,
          }),
        ),
      },
    });
    const session = createPlaybackSession(deps);
    await session.play("song-1");
    onClockChange.mockClear();

    await session.setVolume(0.5);

    expect(deps.transport.setVolume).toHaveBeenCalledWith(0.5);
    expect(onClockChange).not.toHaveBeenCalled();
    expect(session.getPositionClock().snapshot?.volume).toBe(1);
  });

  test("setStemVolume does not publish when the response is stale", async () => {
    const onClockChange = vi.fn();
    const deps = mockDeps({
      onClockChange,
      transport: {
        play: vi.fn().mockResolvedValue(
          snapshot({
            song_id: "song-1",
            is_playing: true,
            transport_generation: 2,
          }),
        ),
        setStemVolume: vi.fn().mockResolvedValue(
          snapshot({
            song_id: "song-1",
            transport_generation: 1,
            stem_volumes: { vocals: 0.2, drums: 1, bass: 1, other: 1 },
          }),
        ),
      },
    });
    const session = createPlaybackSession(deps);
    await session.play("song-1");
    onClockChange.mockClear();

    await session.setStemVolume("vocals", 0.2);

    expect(deps.transport.setStemVolume).toHaveBeenCalledWith("vocals", 0.2);
    expect(onClockChange).not.toHaveBeenCalled();
  });
});

describe("F6: guards against stale loadStems after song change", () => {
  test("skips stems apply when song changed during loadStems()", async () => {
    const onClockChange = vi.fn();
    let sessionRef: ReturnType<typeof createPlaybackSession> | null = null;

    const deps = mockDeps({
      getSeparationStatus: () => completedSeparation(),
      onClockChange,
      transport: {
        play: vi.fn().mockResolvedValue(
          snapshot({
            song_id: "song-1",
            is_playing: true,
            transport_generation: 1,
          }),
        ),
        loadStems: vi.fn().mockImplementation(async () => {
          // Mid-flight song switch (e.g. playNow during stem load).
          sessionRef?.applySnapshot(
            snapshot({
              song_id: "song-2",
              is_playing: true,
              transport_generation: 2,
            }),
          );
          return snapshot({
            song_id: "song-1",
            is_playing: true,
            has_stems: true,
            transport_generation: 1,
          });
        }),
      },
    });

    const session = createPlaybackSession(deps);
    sessionRef = session;
    await session.play("song-1");

    expect(session.getPositionClock().snapshot?.song_id).toBe("song-2");
    expect(session.getPositionClock().snapshot?.has_stems).toBe(false);
  });

  test("applies loadStems snapshot when song has not changed", async () => {
    const onClockChange = vi.fn();
    const deps = mockDeps({
      getSeparationStatus: () => completedSeparation(),
      onClockChange,
      transport: {
        play: vi
          .fn()
          .mockResolvedValue(snapshot({ song_id: "song-1", is_playing: true })),
        loadStems: vi
          .fn()
          .mockResolvedValue(
            snapshot({ song_id: "song-1", is_playing: true, has_stems: true }),
          ),
      },
    });

    const session = createPlaybackSession(deps);
    await session.play("song-1");

    expect(session.getPositionClock().snapshot?.has_stems).toBe(true);
    // play + stems
    expect(onClockChange).toHaveBeenCalledTimes(2);
  });
});

describe("YouTube video transport", () => {
  test("play of yt: id does not invoke local play", async () => {
    const videoPlay = vi.fn().mockResolvedValue(
      snapshot({
        song_id: "yt:abc",
        is_playing: true,
        transport_generation: 1,
      }),
    );
    const stopLocal = vi.fn().mockResolvedValue(undefined);
    const deps = mockDeps({
      transport: {
        play: vi.fn().mockRejectedValue(new Error("local play must not run")),
      },
    });
    deps.videoTransport = {
      play: videoPlay,
      pause: vi.fn(),
      resume: vi.fn(),
      seek: vi.fn(),
      setVolume: vi.fn(),
      teardown: vi.fn(),
      isActive: () => true,
    };
    deps.stopLocalAndCancelPreload = stopLocal;
    const session = createPlaybackSession(deps);
    await session.playNow("yt:abc");
    expect(deps.transport.play).not.toHaveBeenCalled();
    expect(stopLocal).toHaveBeenCalled();
    expect(videoPlay).toHaveBeenCalledWith("yt:abc");
  });

  test("play of a library hash after YouTube tears down the video transport", async () => {
    const teardown = vi.fn().mockResolvedValue(undefined);
    const localPlay = vi
      .fn()
      .mockResolvedValue(snapshot({ song_id: "hash-1", is_playing: true }));
    const deps = mockDeps({ transport: { play: localPlay } });
    deps.videoTransport = {
      play: vi.fn(),
      pause: vi.fn(),
      resume: vi.fn(),
      seek: vi.fn(),
      setVolume: vi.fn(),
      teardown,
      isActive: () => true,
    };
    const session = createPlaybackSession(deps);
    await session.playNow("hash-1");
    expect(teardown).toHaveBeenCalled();
    expect(localPlay).toHaveBeenCalledWith("hash-1");
  });

  test("YouTube ended dequeues and plays the next id", async () => {
    const videoPlay = vi.fn().mockImplementation(async (id: string) =>
      snapshot({
        song_id: id,
        is_playing: true,
        transport_generation: 2,
      }),
    );
    const deps = mockDeps({
      queue: { dequeue: vi.fn().mockReturnValue("yt:next") },
    });
    deps.videoTransport = {
      play: videoPlay,
      pause: vi.fn(),
      resume: vi.fn(),
      seek: vi.fn(),
      setVolume: vi.fn(),
      teardown: vi.fn(),
      isActive: () => true,
    };
    const session = createPlaybackSession(deps);
    session.applySnapshot(
      snapshot({
        song_id: "yt:abc",
        is_playing: true,
        transport_generation: 1,
      }),
    );
    await session.onEnded("yt:abc");
    expect(videoPlay).toHaveBeenCalledWith("yt:next");
    expect(deps.transport.play).not.toHaveBeenCalled();
  });

  test("pause, resume, seek, and volume drive the video transport", async () => {
    const video = {
      play: vi.fn().mockResolvedValue(
        snapshot({
          song_id: "yt:abc",
          is_playing: true,
          transport_generation: 1,
        }),
      ),
      pause: vi.fn().mockResolvedValue(
        snapshot({
          song_id: "yt:abc",
          is_playing: false,
          transport_generation: 1,
        }),
      ),
      resume: vi.fn().mockResolvedValue(
        snapshot({
          song_id: "yt:abc",
          is_playing: true,
          transport_generation: 1,
        }),
      ),
      seek: vi.fn().mockResolvedValue(
        snapshot({
          song_id: "yt:abc",
          transport_generation: 2,
          position_ms: 1500,
        }),
      ),
      setVolume: vi.fn().mockResolvedValue(
        snapshot({
          song_id: "yt:abc",
          transport_generation: 1,
          volume: 0.4,
        }),
      ),
      teardown: vi.fn(),
      isActive: () => true,
    };
    const deps = mockDeps();
    deps.videoTransport = video;
    deps.stopLocalAndCancelPreload = vi.fn().mockResolvedValue(undefined);
    const session = createPlaybackSession(deps);
    await session.playNow("yt:abc");
    await session.pause();
    await session.resume();
    await session.seek(1500);
    await session.setVolume(0.4);
    await session.setStemVolume("vocals", 0.2);
    await session.loadStems();
    expect(video.pause).toHaveBeenCalled();
    expect(video.resume).toHaveBeenCalled();
    expect(video.seek).toHaveBeenCalledWith(1500);
    expect(video.setVolume).toHaveBeenCalledWith(0.4);
    expect(deps.transport.pause).not.toHaveBeenCalled();
    expect(deps.transport.setStemVolume).not.toHaveBeenCalled();
    expect(deps.transport.loadStems).not.toHaveBeenCalled();
  });

  test("play of yt: without a video transport throws", async () => {
    const deps = mockDeps();
    const session = createPlaybackSession(deps);
    await expect(session.playNow("yt:abc")).rejects.toThrow(
      "video transport is not available",
    );
    expect(deps.transport.play).not.toHaveBeenCalled();
  });
});

describe("online preview queue ids", () => {
  test("round-trip the remote id and reject other ids", () => {
    expect(onlinePreviewQueueId("alpha", "42")).toBe("stream:alpha:42");
    expect(isOnlinePreviewQueueId("stream:alpha:42")).toBe(true);
    expect(isOnlinePreviewQueueId("yt:42")).toBe(false);
    expect(onlinePreviewReference("stream:alpha:42")).toEqual({
      sourceId: "alpha",
      remoteTrackId: "42",
    });
    expect(onlinePreviewReference("abc123")).toBeNull();
  });
  test("keeps equal opaque ids distinct across sources and rejects malformed references", () => {
    expect(onlinePreviewQueueId("alpha", "same:/id%雪")).toBe(
      "stream:alpha:same%3A%2Fid%25%E9%9B%AA",
    );
    expect(onlinePreviewQueueId("beta", "same:/id%雪")).not.toBe(
      onlinePreviewQueueId("alpha", "same:/id%雪"),
    );
    expect(
      onlinePreviewReference("stream:alpha:same%3A%2Fid%25%E9%9B%AA"),
    ).toEqual({
      sourceId: "alpha",
      remoteTrackId: "same:/id%雪",
    });
    expect(onlinePreviewReference("stream:alpha:%ZZ")).toBeNull();
    expect(onlinePreviewReference("stream:unknown:")).toBeNull();
    expect(onlinePreviewReference("stream:Bad:id")).toBeNull();
  });
});
