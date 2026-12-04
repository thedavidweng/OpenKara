use super::{FadeState, PlaybackController, PlaybackStateSnapshot, TrackTransitionedEvent};
use crate::audio::{
    decode::DecodedAudio,
    dynamic_stems::{PreviewStemChannel, PreviewStemRole},
    eq::EqProcessor,
    output::{render_output_buffer, ResamplerCache},
    peaks::{PeakAccumulator, PeakRing},
    streaming::{create_stream_pair, StreamingTrack},
};

const RATE: u32 = 44_100;

struct Output {
    cache: ResamplerCache,
    incoming: ResamplerCache,
    eq: EqProcessor,
    peaks: PeakAccumulator,
    ring: PeakRing,
    samples: [f32; 1024],
}

impl Output {
    fn new() -> Self {
        Self {
            cache: ResamplerCache::new(),
            incoming: ResamplerCache::new(),
            eq: EqProcessor::new(RATE, 2),
            peaks: PeakAccumulator::new(),
            ring: PeakRing::new(),
            samples: [0.0; 1024],
        }
    }

    fn render(&mut self, playback: &mut PlaybackController) -> usize {
        render_output_buffer(
            playback,
            &mut self.samples,
            &mut Vec::new(),
            &mut Vec::new(),
            &mut [],
            RATE,
            2,
            &mut self.cache,
            &mut self.incoming,
            &mut self.eq,
            &mut self.peaks,
            &self.ring,
        ) / 2
    }
}

fn audio() -> DecodedAudio {
    DecodedAudio {
        sample_rate_hz: RATE,
        channels: 2,
        duration_ms: 4000,
        samples: (0..RATE * 4)
            .flat_map(|i| {
                let value = if i < RATE * 2 { 0.25 } else { -0.25 };
                [value, -value]
            })
            .collect(),
    }
}

fn local() -> PlaybackController {
    let mut controller = PlaybackController::default();
    controller.start_track("local".into(), audio(), 0);
    controller.fade = FadeState::None;
    controller
}

#[test]
fn track_transition_serializes_the_incoming_playback_snapshot() {
    let state = PlaybackStateSnapshot {
        song_id: Some("second".to_owned()),
        transport_generation: 2,
        ..PlaybackStateSnapshot::idle()
    };
    let serialized_state = serde_json::to_value(&state).unwrap();
    let event = TrackTransitionedEvent {
        transition_serial: 2,
        from_song_id: "first".to_owned(),
        to_song_id: "second".to_owned(),
        state,
    };
    let payload = serde_json::to_value(event).unwrap();
    assert_eq!(payload["state"], serialized_state);
    assert_eq!(payload["state"]["song_id"], payload["to_song_id"]);
}

#[test]
fn bypass_to_half_tempo_advances_only_presented_frames() {
    let mut playback = local();
    let mut output = Output::new();
    output.render(&mut playback);
    let before = playback.current_track.as_ref().unwrap().render_frame;
    playback.set_tempo_rate(0.5);
    for callback in 1..=8 {
        assert_eq!(output.render(&mut playback), 512);
        assert_eq!(
            playback.current_track.as_ref().unwrap().render_frame,
            before + callback * 256
        );
    }
}

#[test]
fn position_does_not_finish_before_dsp_tail() {
    let mut playback = local();
    playback.set_tempo_rate(0.5);
    let mut output = Output::new();
    let mut callbacks = 0;
    loop {
        output.render(&mut playback);
        let snapshot = playback.snapshot();
        if !snapshot.is_playing {
            break;
        }
        assert!(snapshot.position_ms < snapshot.duration_ms.unwrap());
        callbacks += 1;
        assert!(callbacks < 1000);
    }
    assert_eq!(playback.snapshot().position_ms, 4000);
}

#[test]
fn source_frame_clock_tracks_tempo_and_pitch_until_the_tail_drains() {
    for (pitch, tempo) in [(0, 0.5), (6, 1.0), (-6, 1.25), (6, 1.5)] {
        let mut playback = local();
        playback.set_pitch_semitones(pitch);
        playback.set_tempo_rate(tempo);
        let mut output = Output::new();
        let mut frames = 0;
        while frames < RATE as usize {
            frames += output.render(&mut playback);
        }
        let expected_ms = frames as f32 * tempo * 1000.0 / RATE as f32;
        let actual_ms = playback.snapshot().position_ms as f32;
        assert!(
            (actual_ms - expected_ms).abs() < 45.0,
            "{pitch}/{tempo}: {actual_ms} != {expected_ms}"
        );
        let mut previous = actual_ms as u64;
        while playback.snapshot().is_playing {
            let count = output.render(&mut playback);
            frames += count;
            let position = playback.snapshot().position_ms;
            assert!(position >= previous);
            previous = position;
            assert!(frames < RATE as usize * 9);
            assert!(count > 0 || !playback.snapshot().is_playing);
        }
        assert_eq!(playback.snapshot().position_ms, 4000);
        assert!((frames as f32 / (RATE as f32 * 4.0 / tempo) - 1.0).abs() < 0.03);
    }
}

#[test]
fn seek_clears_dsp_history_and_pause_keeps_it() {
    let mut playback = local();
    playback.set_pitch_semitones(6);
    playback.set_tempo_rate(0.5);
    let mut output = Output::new();
    assert!(output.render(&mut playback) > 0);
    playback.pause(0).unwrap();
    playback.current_track.as_mut().unwrap().is_playing = false;
    playback.fade = FadeState::None;
    let paused = playback.snapshot().position_ms;
    assert_eq!(output.render(&mut playback), 0);
    assert_eq!(playback.snapshot().position_ms, paused);
    playback.play(0).unwrap();
    playback.fade = FadeState::None;
    assert!(output.render(&mut playback) > 0);
    let snapshot = playback.seek(3000, 0).unwrap();
    assert_eq!(snapshot.position_ms, 3000);
    playback.fade = FadeState::None;
    assert!(output.render(&mut playback) > 0);
    assert!(output
        .samples
        .as_chunks::<2>()
        .0
        .iter()
        .all(|s| s[0] < -0.2 && s[1] > 0.2));
}

#[test]
fn live_parameter_changes_do_not_reset_the_source_clock() {
    let mut playback = local();
    let mut output = Output::new();
    for _ in 0..90 {
        output.render(&mut playback);
    }
    let before = playback.snapshot().position_ms;
    playback.set_pitch_semitones(-6);
    playback.set_tempo_rate(1.5);
    assert_eq!(playback.snapshot().position_ms, before);
    assert!(output.render(&mut playback) > 0);
    let after = playback.snapshot().position_ms;
    assert!(after > before && after < before + 60);
    assert!(output.samples.iter().any(|s| s.abs() > 0.2));
    playback.set_pitch_semitones(0);
    playback.set_tempo_rate(1.0);
    assert_eq!(playback.snapshot().position_ms, after);
    assert!(output.render(&mut playback) > 0);
    assert!(playback.snapshot().position_ms >= after);
    assert!(
        output
            .samples
            .as_chunks::<2>()
            .0
            .iter()
            .all(|s| *s == [0.25, -0.25]),
        "unity must bypass the processor"
    );
}

#[test]
fn commands_clamp_and_every_track_load_resets_parameters() {
    let mut playback = local();
    assert_eq!(playback.set_pitch_semitones(i8::MIN).pitch_semitones, -6);
    assert_eq!(playback.set_pitch_semitones(i8::MAX).pitch_semitones, 6);
    assert_eq!(playback.set_tempo_rate(f32::NEG_INFINITY).tempo_rate, 0.5);
    assert_eq!(playback.set_tempo_rate(f32::INFINITY).tempo_rate, 1.5);
    assert_eq!(playback.set_tempo_rate(f32::NAN).tempo_rate, 1.0);
    for kind in 0..3 {
        playback.set_pitch_semitones(5);
        playback.set_tempo_rate(0.7);
        let snapshot = match kind {
            0 => playback.start_track_loading("next"),
            1 => playback.start_track("next".into(), audio(), 0),
            _ => {
                let (_producer, consumer) = create_stream_pair(RATE, 2);
                playback.start_track_streaming(
                    "stream".into(),
                    RATE,
                    2,
                    0,
                    StreamingTrack::Single { consumer },
                    0,
                )
            }
        };
        assert_eq!(snapshot.pitch_semitones, 0);
        assert_eq!(snapshot.tempo_rate, 1.0);
    }
}

#[test]
fn unknown_duration_dynamic_stems_end_only_after_every_stem_and_dsp_drain() {
    for (tempo, supplied_ms) in [0.5, 1.0, 1.5]
        .into_iter()
        .flat_map(|tempo| [0, 990, 1040].map(|ms| (tempo, ms)))
    {
        let mut consumers = Vec::new();
        let mut channels = Vec::new();
        for i in 0..4 {
            let (mut producer, consumer) = create_stream_pair(RATE, 2);
            let frames = RATE as usize + i * 100;
            assert_eq!(producer.push_samples(&vec![0.05; frames * 2]), frames * 2);
            producer.set_eof();
            consumers.push(consumer);
            channels.push(PreviewStemChannel::new(
                format!("stem_{i}"),
                PreviewStemRole::Accompaniment,
                None,
            ));
        }
        let mut playback = PlaybackController::default();
        playback.start_track_streaming(
            "preview".into(),
            RATE,
            2,
            supplied_ms,
            StreamingTrack::DynamicStems {
                channels,
                consumers,
            },
            0,
        );
        playback.fade = FadeState::None;
        playback.set_tempo_rate(tempo);
        let mut output = Output::new();
        let mut frames = 0;
        while playback.snapshot().is_playing {
            frames += output.render(&mut playback);
            assert!(frames < RATE as usize * 3);
        }
        assert!(playback.current_track_reached_eof());
        assert!(!playback.dsp_pending);
        let snapshot = playback.snapshot();
        assert_eq!(
            snapshot.position_ms,
            (u64::from(RATE) + 300) * 1000 / u64::from(RATE)
        );
        assert_eq!(snapshot.duration_ms, Some(snapshot.position_ms));
    }
}

#[test]
fn live_unity_reset_drains_nonrewindable_stems_without_skips_or_gaps() {
    for (pitch, tempo) in [(0, 0.5), (6, 1.0), (-6, 1.5)] {
        let total = RATE as usize;
        let mut consumers = Vec::new();
        let mut channels = Vec::new();
        for i in 0..2 {
            let (mut producer, consumer) = create_stream_pair(RATE, 2);
            assert_eq!(producer.push_samples(&vec![0.125; total * 2]), total * 2);
            producer.set_eof();
            consumers.push(consumer);
            channels.push(PreviewStemChannel::new(
                format!("stem_{i}"),
                PreviewStemRole::Accompaniment,
                None,
            ));
        }
        let mut playback = PlaybackController::default();
        playback.start_track_streaming(
            "unity-drain".into(),
            RATE,
            2,
            1000,
            StreamingTrack::DynamicStems {
                channels,
                consumers,
            },
            0,
        );
        playback.fade = FadeState::None;
        playback.set_pitch_semitones(pitch);
        playback.set_tempo_rate(tempo);
        let mut output = Output::new();
        assert_eq!(output.render(&mut playback), 512);
        let before = playback.current_render_frame();
        playback.set_pitch_semitones(0);
        playback.set_tempo_rate(1.0);
        let mut rendered = 512;
        for callback in 0..100 {
            let count = output.render(&mut playback);
            rendered += count;
            if playback.snapshot().is_playing {
                assert_eq!(count, 512, "callback {callback} must not leave a drain gap");
                assert!(output.samples.iter().all(|s| *s > 0.0));
                if callback > 12 {
                    assert!(
                        output.samples.iter().all(|s| *s == 0.25),
                        "bit-exact bypass"
                    );
                }
            } else {
                break;
            }
        }
        assert!(!playback.snapshot().is_playing);
        assert_eq!(playback.current_render_frame(), total as u64);
        assert_eq!(rendered, 512 + total - before as usize, "{pitch}/{tempo}");
        assert!(!playback.dsp_pending);
    }
}

#[test]
fn underestimated_streaming_duration_keeps_advancing_past_estimate() {
    for tempo in [0.5, 1.0] {
        let total = RATE as usize * 12;
        let samples = vec![0.25; total * 2];
        let (mut producer, consumer) = create_stream_pair(RATE, 2);
        let mut pushed = producer.push_samples(&samples);
        let mut playback = PlaybackController::default();
        playback.start_track_streaming(
            "underestimated".into(),
            RATE,
            2,
            10_000,
            StreamingTrack::Single { consumer },
            0,
        );
        playback.fade = FadeState::None;
        playback.set_tempo_rate(tempo);
        let mut output = Output::new();
        let mut previous = 0;
        let mut passed_estimate = false;
        for _ in 0..2200 {
            output.render(&mut playback);
            let snapshot = playback.snapshot();
            let raw = playback.current_render_frame() * 1000 / u64::from(RATE);
            assert_eq!(snapshot.position_ms, raw);
            assert!(snapshot.position_ms >= previous);
            previous = snapshot.position_ms;
            if !snapshot.is_playing {
                break;
            }
            assert!(snapshot.position_ms < snapshot.duration_ms.unwrap());
            passed_estimate |= snapshot.position_ms > 10_000;
            pushed += producer.push_samples(&samples[pushed..]);
            if pushed == samples.len() {
                producer.set_eof();
            }
        }
        assert!(passed_estimate);
        let snapshot = playback.snapshot();
        assert!(!snapshot.is_playing);
        assert_eq!(snapshot.position_ms, 12_000);
        assert_eq!(snapshot.duration_ms, Some(12_000));
    }
}

#[test]
fn snapshot_reconciles_decoder_eof_after_last_callback() {
    let (mut producer, consumer) = create_stream_pair(RATE, 2);
    let frames = RATE as usize;
    assert_eq!(producer.push_samples(&vec![0.25; frames * 2]), frames * 2);
    let mut playback = PlaybackController::default();
    playback.start_track_streaming(
        "late-eof".into(),
        RATE,
        2,
        10_000,
        StreamingTrack::Single { consumer },
        0,
    );
    let track = playback.current_track.as_mut().unwrap();
    if let Some(StreamingTrack::Single { consumer }) = &mut track.streaming {
        assert_eq!(consumer.pop_samples(&mut vec![0.0; frames * 2]), frames * 2);
    }
    track.render_frame = frames as u64;
    assert!(playback.snapshot().is_playing);
    producer.set_eof();
    let snapshot = playback.snapshot();
    assert!(!snapshot.is_playing);
    assert_eq!(snapshot.position_ms, 1000);
    assert_eq!(snapshot.duration_ms, Some(1000));
}
