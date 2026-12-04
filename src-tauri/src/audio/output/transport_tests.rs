use super::*;

fn render(controller: &mut PlaybackController, cache: &mut ResamplerCache) -> Vec<f32> {
    let mut output = vec![0.0; 1024];
    let rendered = render_output_buffer(
        controller,
        &mut output,
        &mut Vec::new(),
        &mut Vec::new(),
        &mut [0.0; 2048],
        48_000,
        2,
        cache,
        &mut ResamplerCache::new(),
        &mut EqProcessor::new(48_000, 2),
        &mut PeakAccumulator::new(),
        &PeakRing::new(),
    );
    assert_eq!(rendered, output.len());
    output
}

fn wait_for_seek(controller: &mut PlaybackController) {
    if let Some(streaming) = controller
        .current_track
        .as_mut()
        .unwrap()
        .streaming
        .as_mut()
    {
        let deadline = std::time::Instant::now() + Duration::from_secs(3);
        loop {
            streaming.acknowledge_flush_if_needed();
            if streaming.all_consumers_above_high_water() {
                break;
            }
            assert!(std::time::Instant::now() < deadline, "seek did not refill");
            std::thread::sleep(Duration::from_millis(1));
        }
    }
    controller.fade = crate::audio::playback::FadeState::None;
}

#[test]
fn device_rate_seek_with_persistent_cache_matches_fresh_render() {
    let mut controller = PlaybackController::default();
    let samples = (0..44_100)
        .flat_map(|frame| {
            let t = frame as f32 / 44_100.0;
            [
                (t * 440.0 * std::f32::consts::TAU).sin() * 0.4,
                (t * 733.0 * std::f32::consts::TAU).sin() * 0.3,
            ]
        })
        .collect();
    controller.start_track(
        "seek-resample".into(),
        DecodedAudio {
            sample_rate_hz: 44_100,
            channels: 2,
            duration_ms: 1000,
            samples,
        },
        0,
    );
    check_persistent_cache(&mut controller);
}

#[test]
fn streaming_device_rate_seek_with_persistent_cache_matches_fresh_render() {
    use crate::audio::streaming::{spawn_decode_producer, StreamingTrack};
    let path =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/audio/fixture.wav");
    let (consumer, metadata, handle) = spawn_decode_producer(&path).unwrap();
    let mut controller = PlaybackController::default();
    controller.start_track_streaming(
        "streaming-seek-resample".into(),
        metadata.sample_rate_hz,
        metadata.channels,
        metadata.duration_ms.unwrap(),
        StreamingTrack::Single { consumer },
        0,
    );
    check_persistent_cache(&mut controller);
    drop(controller);
    handle.join().unwrap().unwrap();
}

fn check_persistent_cache(controller: &mut PlaybackController) {
    wait_for_seek(controller);
    let mut persistent = ResamplerCache::new();
    for _ in 0..7 {
        render(controller, &mut persistent);
    }
    let capacity = persistent.cache.capacity();
    let pointers: Vec<_> = persistent
        .cache
        .iter()
        .map(|(key, entry)| (*key, entry as *const _))
        .collect();
    controller.seek(0, 0).unwrap();
    wait_for_seek(controller);
    let actual: Vec<_> = (0..4)
        .flat_map(|_| render(controller, &mut persistent))
        .collect();
    assert_eq!(persistent.cache.capacity(), capacity);
    for (key, pointer) in pointers {
        assert_eq!(
            &persistent.cache[&key] as *const _, pointer,
            "reset must retain entries"
        );
    }
    controller.seek(0, 0).unwrap();
    wait_for_seek(controller);
    let mut fresh = ResamplerCache::new();
    let expected: Vec<_> = (0..4)
        .flat_map(|_| render(controller, &mut fresh))
        .collect();
    let error = actual
        .iter()
        .zip(&expected)
        .map(|(a, b)| (a - b).abs())
        .fold(0.0_f32, f32::max);
    assert!(error < 1e-6, "pre-seek delay-line PCM leaked: {error}");
}
