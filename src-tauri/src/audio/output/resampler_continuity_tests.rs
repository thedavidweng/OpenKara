use super::*;
use crate::audio::streaming::{create_stream_pair, StreamingTrack};

const SOURCE_RATE: u32 = 44_100;
const DEVICE_RATE: u32 = 48_000;

fn sine_stream(frames: usize) -> PlaybackController {
    let (mut producer, consumer) = create_stream_pair(SOURCE_RATE, 2);
    let samples: Vec<f32> = (0..frames)
        .flat_map(|frame| {
            let t = frame as f32 / SOURCE_RATE as f32;
            [
                (t * 440.0 * std::f32::consts::TAU).sin() * 0.4,
                (t * 733.0 * std::f32::consts::TAU).sin() * 0.3,
            ]
        })
        .collect();
    assert_eq!(producer.push_samples(&samples), samples.len());
    producer.set_eof();
    let mut controller = PlaybackController::default();
    controller.start_track_streaming(
        "resampled".into(),
        SOURCE_RATE,
        2,
        (frames as u64) * 1000 / u64::from(SOURCE_RATE),
        StreamingTrack::Single { consumer },
        0,
    );
    controller.fade = crate::audio::playback::FadeState::None;
    controller
}

fn render(
    controller: &mut PlaybackController,
    cache: &mut ResamplerCache,
    frames: usize,
) -> Vec<f32> {
    let mut output = vec![0.0; frames * 2];
    let rendered = render_output_buffer(
        controller,
        &mut output,
        &mut Vec::new(),
        &mut Vec::new(),
        &mut [0.0; 2048],
        DEVICE_RATE,
        2,
        cache,
        &mut ResamplerCache::new(),
        &mut EqProcessor::new(DEVICE_RATE, 2),
        &mut PeakAccumulator::new(),
        &PeakRing::new(),
    );
    output.truncate(rendered);
    output
}

fn entry_pointers(cache: &ResamplerCache) -> Vec<((u32, u32, usize), usize)> {
    let mut pointers: Vec<_> = cache
        .cache
        .iter()
        .map(|(key, entry)| (*key, entry as *const _ as usize))
        .collect();
    pointers.sort();
    pointers
}

#[test]
fn partial_callbacks_continue_one_sinc_state_without_drops_or_repeats() {
    let sizes = [512, 512, 137, 375, 512, 64, 448, 1000, 24, 512];
    let total: usize = sizes.iter().sum();
    let mut split = sine_stream(SOURCE_RATE as usize * 3 / 2);
    let mut split_cache = ResamplerCache::new();
    let mut actual = Vec::new();
    let mut prewarmed = None;
    for size in sizes {
        let chunk = render(&mut split, &mut split_cache, size);
        assert_eq!(
            chunk.len(),
            size * 2,
            "callback of {size} frames left a gap"
        );
        actual.extend(chunk);
        let pointers = entry_pointers(&split_cache);
        if let Some(expected) = &prewarmed {
            assert_eq!(&pointers, expected, "partial callback rebuilt a resampler");
        } else {
            prewarmed = Some(pointers);
        }
    }
    assert_eq!(split_cache.cache.len(), 2, "one resampler per channel");

    let mut steady = sine_stream(SOURCE_RATE as usize * 3 / 2);
    let mut steady_cache = ResamplerCache::new();
    let mut expected = Vec::new();
    while expected.len() < total * 2 {
        expected.extend(render(&mut steady, &mut steady_cache, 512));
    }
    expected.truncate(total * 2);
    let error = actual
        .iter()
        .zip(&expected)
        .map(|(a, b)| (a - b).abs())
        .fold(0.0_f32, f32::max);
    assert!(error < 1e-6, "split callbacks diverged by {error}");
}

#[test]
fn dsp_to_unity_handoff_reuses_prewarmed_resamplers_and_drains_every_frame() {
    for (pitch, tempo) in [(3, 1.0), (0, 0.5)] {
        let total = SOURCE_RATE as usize * 3 / 2;
        let mut split = sine_stream(total);
        let mut steady = sine_stream(total);
        let mut split_cache = ResamplerCache::new();
        let mut steady_cache = ResamplerCache::new();
        split.set_pitch_semitones(pitch);
        split.set_tempo_rate(tempo);
        steady.set_pitch_semitones(pitch);
        steady.set_tempo_rate(tempo);
        for _ in 0..4 {
            assert_eq!(render(&mut split, &mut split_cache, 512).len(), 1024);
            assert_eq!(render(&mut steady, &mut steady_cache, 512).len(), 1024);
        }
        let prewarmed = entry_pointers(&split_cache);
        assert_eq!(
            prewarmed.len(),
            2,
            "track start must prewarm the resamplers"
        );
        split.set_pitch_semitones(0);
        split.set_tempo_rate(1.0);
        steady.set_pitch_semitones(0);
        steady.set_tempo_rate(1.0);

        let split_sizes = [4096, 137, 512, 64, 448, 1000, 24];
        let mut actual = Vec::new();
        let mut callback = 0;
        while split.snapshot().is_playing {
            let size = split_sizes[callback % split_sizes.len()];
            let chunk = render(&mut split, &mut split_cache, size);
            if split.snapshot().is_playing {
                assert_eq!(chunk.len(), size * 2, "callback {callback} left a gap");
            }
            assert_eq!(
                entry_pointers(&split_cache),
                prewarmed,
                "handoff built a resampler"
            );
            actual.extend(chunk);
            callback += 1;
            assert!(callback < 400);
        }
        assert!(
            split_cache
                .cache
                .values()
                .any(|entry| entry.output[0].iter().any(|sample| *sample != 0.0)),
            "the post-drain remainder must enter the normal resampling path"
        );
        assert_eq!(split.current_render_frame(), total as u64);
        assert!(!split.dsp_pending);
        assert!(!split_cache.has_carry());

        let mut expected = Vec::new();
        let mut callbacks = 0;
        while steady.snapshot().is_playing {
            expected.extend(render(&mut steady, &mut steady_cache, 512));
            callbacks += 1;
            assert!(callbacks < 400);
        }
        let error = actual
            .iter()
            .zip(&expected)
            .map(|(a, b)| (a - b).abs())
            .fold(0.0_f32, f32::max);
        assert_eq!(
            actual.len(),
            expected.len(),
            "handoff dropped or repeated PCM"
        );
        assert!(error < 1e-6, "handoff diverged by {error}");
    }
}
