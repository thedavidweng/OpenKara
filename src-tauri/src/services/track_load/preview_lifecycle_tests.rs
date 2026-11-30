use super::*;
use crate::{
    audio::{
        coordinator::{spawn_coordinator, CoordinatorRuntime},
        crossfade::CROSSFADE_SCRATCH_FRAMES,
        eq::EqProcessor,
        output::{render_output_buffer, ResamplerCache},
        peaks::PeakAccumulator,
    },
    cache,
    catalog::ResolvedMultitrack,
    library_root::LibraryRoot,
    source_host::{
        test_support::{fixture_manifest, RegistryFixture},
        HostConfig,
    },
    state::{PlaybackState, SeparationState},
};
use std::{
    sync::{atomic::Ordering, Weak},
    thread::JoinHandle,
    time::Instant,
};
use tauri::test::{mock_app, MockRuntime};

const MEDIA_URL: &str = "https://media.openkara.test/preview.mux";
const OGG: &[u8] = include_bytes!("../../../tests/fixtures/audio/fixture.ogg");

fn mux_fixture() -> (Vec<u8>, ResolvedMultitrack) {
    let mut body = vec![0x01, 0xCE, 0xD7, 0x0E];
    for id in [2, 3] {
        body.push(id);
        body.extend((OGG.len() as u32).to_be_bytes());
    }
    for id in [2, 3] {
        body.push(id);
        body.extend((OGG.len() as u32).to_be_bytes());
        body.extend(0u32.to_be_bytes());
        body.extend(OGG);
    }
    let resolved = serde_json::from_value(serde_json::json!({
        "container": {
            "format": "kit_mux_v1", "url": MEDIA_URL,
            "size_bytes": body.len(), "duration_ms": 1000
        },
        "stems": [
            {"id": "accompaniment", "entry_id": 2, "role": "accompaniment",
             "file_extension": "ogg", "size_bytes": OGG.len()},
            {"id": "lead_vocal", "entry_id": 3, "role": "lead_vocal",
             "file_extension": "ogg", "size_bytes": OGG.len()}
        ]
    }))
    .unwrap();
    (body, resolved)
}

struct Fixture {
    state: AppState,
    app: tauri::App<MockRuntime>,
    database: rusqlite::Connection,
    coordinator: Option<JoinHandle<()>>,
    _root: tempfile::TempDir,
}

impl Fixture {
    fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        let library = LibraryRoot::create(&root.path().join("library")).unwrap();
        let database = cache::open_database(&library.database_path()).unwrap();
        cache::apply_migrations(&database).unwrap();
        let mut state = AppState::test_fixture();
        let (playback, receiver) = PlaybackState::new(state.playback.playback.clone());
        state.playback = playback;
        state.separation = SeparationState::test_fixture();
        state.shell.app_data_dir = root.path().join("app-data");
        *state.shell.library.lock().unwrap() = Some(library);
        // Render through the real callback below, without a device or wall clock.
        state
            .playback
            .audio_output_started
            .store(true, Ordering::SeqCst);
        let app = mock_app();
        let p = &state.playback;
        let coordinator = spawn_coordinator(
            CoordinatorRuntime {
                app_handle: app.handle().clone(),
                playback: p.playback.clone(),
                cdg_state: p.cdg_state.clone(),
                latest_request_id: p.playback_request_id.clone(),
                output_started: p.audio_output_started.clone(),
                output_start_lock: p.audio_output_start_lock.clone(),
                airplay: state.airplay.clone(),
                shutdown: state.shell.shutdown.clone(),
                peak_ring: p.peak_ring.clone(),
                output_format: p.output_format.clone(),
            },
            receiver,
        );
        Self {
            state,
            app,
            database,
            coordinator: Some(coordinator),
            _root: root,
        }
    }

    fn assert_isolated(&self) {
        for table in ["songs", "stems", "playlists"] {
            let count: i64 = self
                .database
                .query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |row| {
                    row.get(0)
                })
                .unwrap();
            assert_eq!(count, 0, "preview must not write {table}");
        }
        let separation = &self.state.separation;
        assert!(separation.separation_statuses.lock().unwrap().is_empty());
        assert!(separation.separation_cancels.lock().unwrap().is_empty());
        assert!(!separation.batch_running.load(Ordering::SeqCst));
        assert!(separation.batch_current_song.lock().unwrap().is_none());
    }

    fn wait(&self, label: &str, mut ready: impl FnMut() -> bool) {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            self.assert_isolated();
            if ready() {
                return;
            }
            assert!(Instant::now() < deadline, "timed out: {label}");
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    fn start(
        &self,
        host: &SourceHost,
        track: &str,
        resolved: ResolvedMultitrack,
    ) -> (u64, Weak<WorkLease>, Cancellation, JoinHandle<()>) {
        let work = Arc::new(host.acquire_work("fixture", WorkKind::Preview).unwrap());
        let lease = Arc::downgrade(&work);
        let cancellation = work.cancellation();
        let request = PlaybackRequest::begin(&self.state.playback).unwrap();
        let id = request.id();
        let ctx = PreviewContext {
            state: self.state.clone(),
            app_handle: self.app.handle().clone(),
            request,
            song_id: streaming_preview_queue_id("fixture", track),
            source_id: "fixture".into(),
            remote_track_id: track.into(),
            host: host.clone(),
            work,
            cancellation: cancellation.clone(),
        };
        let (reply, mut receiver) = tokio::sync::oneshot::channel();
        ctx.send(PlaybackCommand::BeginLoad {
            request_id: id,
            song_id: ctx.song_id.clone(),
            reply,
        })
        .unwrap();
        self.wait("BeginLoad reply", || match receiver.try_recv() {
            Ok(result) => {
                result.unwrap();
                true
            }
            Err(tokio::sync::oneshot::error::TryRecvError::Empty) => false,
            Err(error) => panic!("BeginLoad reply disconnected: {error}"),
        });
        let supervisor = supervise_preview(ctx.clone());
        multitrack::start(&ctx, resolved).unwrap();
        self.wait("InstallReady", || {
            let mut playback = self.state.playback.playback.lock().unwrap();
            let snapshot = playback.snapshot();
            snapshot.song_id.as_deref() == Some(ctx.song_id.as_str())
                && snapshot.preview_stems.len() == 2
                && snapshot.state != "loading"
        });
        (id, lease, cancellation, supervisor)
    }

    fn path(&self, id: u64) -> std::path::PathBuf {
        self.state
            .shell
            .app_data_dir
            .join(PREVIEW_CACHE_DIR)
            .join(format!("mux-{id}"))
    }

    fn assert_stems_cached(&self, id: u64) {
        let dir = self.path(id);
        assert!(dir.is_dir());
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 2);
        for index in 0..2 {
            assert_eq!(
                std::fs::read(dir.join(format!("stem-{index}"))).unwrap(),
                OGG
            );
        }
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        self.state
            .playback
            .playback_request_id
            .fetch_add(1, Ordering::SeqCst);
        self.state.playback.playback.lock().unwrap().clear_track();
        self.state.shell.shutdown.store(true, Ordering::SeqCst);
        let (reply, _) = tokio::sync::oneshot::channel();
        let _ = self
            .state
            .playback
            .command_tx
            .send(PlaybackCommand::Pause { reply });
        self.coordinator.take().unwrap().join().unwrap();
    }
}

#[test]
fn replacement_and_natural_eof_release_multitrack_cache_and_work_without_library_or_separation() {
    let fixture = Fixture::new();
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let (body, resolved) = mux_fixture();
    let (host, _registry) = runtime.block_on(async {
        let mut registry = RegistryFixture::new("org.openkara").await;
        let mut manifest = fixture_manifest("fixture", "1.0.0");
        manifest.protocol.minor = 3;
        manifest.media_origins = vec!["https://media.openkara.test".into()];
        registry.publish(&[manifest]).await;
        let mut config =
            HostConfig::fixture(fixture._root.path().join("source-host"), "0.17.0".into());
        config.add_fixture_resource(
            MEDIA_URL.into(),
            vec!["93.184.216.34".parse().unwrap()],
            body,
        );
        let host = SourceHost::new(config).await.unwrap();
        host.add_registry(&registry.url()).await.unwrap();
        host.install_package(
            registry.registry_id(),
            &registry.package_id("fixture"),
            None,
            false,
            false,
        )
        .await
        .unwrap();
        host.set_enabled("fixture", true, false).await.unwrap();
        (host, registry)
    });
    fixture.assert_isolated();
    assert!(host.snapshot("fixture").unwrap().active_work.is_empty());

    let mut output = [0.0; 1024];
    let mut stems = Vec::new();
    let mut mix = Vec::new();
    let mut crossfade = vec![0.0; CROSSFADE_SCRATCH_FRAMES * 2];
    let mut resampler = ResamplerCache::new();
    let mut incoming = ResamplerCache::new();
    let mut eq = EqProcessor::new(44_100, 2);
    let mut peaks = PeakAccumulator::new();
    let mut render = || {
        fixture.assert_isolated();
        let mut playback = fixture.state.playback.playback.lock().unwrap();
        render_output_buffer(
            &mut playback,
            &mut output,
            &mut stems,
            &mut mix,
            &mut crossfade,
            44_100,
            2,
            &mut resampler,
            &mut incoming,
            &mut eq,
            &mut peaks,
            &fixture.state.playback.peak_ring,
        );
        let snapshot = playback.snapshot();
        (snapshot, playback.current_track_reached_eof())
    };
    let (first, first_lease, first_cancel, first_supervisor) =
        fixture.start(&host, "first", resolved.clone());
    fixture.assert_stems_cached(first);
    fixture.wait("first preview advances mid-playback", || {
        let (snapshot, eof) = render();
        snapshot.is_playing && snapshot.position_ms > 0 && !eof
    });
    assert_eq!(host.snapshot("fixture").unwrap().active_work.len(), 1);

    let (second, second_lease, second_cancel, second_supervisor) =
        fixture.start(&host, "second", resolved);
    fixture.wait("replacement retires first preview", || {
        !fixture.path(first).exists()
            && first_lease.upgrade().is_none()
            && first_supervisor.is_finished()
    });
    first_supervisor.join().unwrap();
    assert!(first_cancel.is_cancelled());
    fixture.assert_stems_cached(second);
    assert!(second_lease.upgrade().is_some());
    assert!(!second_cancel.is_cancelled());
    let work = host.snapshot("fixture").unwrap().active_work;
    assert_eq!(work.len(), 1);
    assert_eq!(work[0].kind, WorkKind::Preview);
    fixture.wait("second preview advances mid-playback", || {
        let (snapshot, eof) = render();
        snapshot.is_playing && snapshot.position_ms > 0 && !eof
    });
    assert!(fixture.path(second).is_dir());
    fixture.wait("second preview naturally drains", || {
        let (snapshot, eof) = render();
        !snapshot.is_playing && eof
    });
    fixture.wait("natural EOF releases supervisor, cache and lease", || {
        second_supervisor.is_finished()
            && !fixture.path(second).exists()
            && second_lease.upgrade().is_none()
    });
    second_supervisor.join().unwrap();
    assert!(second_cancel.is_cancelled());
    assert!(host.snapshot("fixture").unwrap().active_work.is_empty());
    fixture.assert_isolated();
    assert_eq!(
        std::fs::read_dir(fixture.path(second).parent().unwrap())
            .unwrap()
            .count(),
        0
    );
    runtime
        .block_on(host.set_enabled("fixture", false, false))
        .unwrap();
}
