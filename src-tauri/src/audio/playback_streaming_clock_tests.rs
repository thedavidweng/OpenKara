use super::PlaybackController;
use crate::audio::streaming::{create_stream_pair, AudioProducer, StreamingTrack};
use std::sync::atomic::Ordering;

const RATE: u32 = 44_100;

fn streaming(estimate_ms: u64) -> (PlaybackController, AudioProducer) {
    let (producer, consumer) = create_stream_pair(RATE, 2);
    let mut controller = PlaybackController::default();
    controller.start_track_streaming(
        "preview".into(),
        RATE,
        2,
        estimate_ms,
        StreamingTrack::Single { consumer },
        0,
    );
    controller.fade = super::FadeState::None;
    (controller, producer)
}

fn set_position_ms(controller: &mut PlaybackController, ms: u64) {
    controller.current_track.as_mut().unwrap().render_frame = ms * u64::from(RATE) / 1000;
}

fn stored_duration_ms(controller: &PlaybackController) -> u64 {
    controller
        .current_track
        .as_ref()
        .unwrap()
        .original_audio
        .duration_ms
}

fn drain_to_natural_end(controller: &mut PlaybackController, producer: &mut AudioProducer) {
    producer.push_samples(&vec![0.0; RATE as usize * 2]);
    producer.set_eof();
    let track = controller.current_track.as_mut().unwrap();
    let mut sink = vec![0.0; RATE as usize * 2];
    track.streaming.as_mut().unwrap().consumers_mut()[0].pop_samples(&mut sink);
    track.render_frame = u64::from(RATE);
}

#[test]
fn natural_end_verdict_is_false_while_open_or_dsp_pending_and_true_once_drained() {
    let (mut controller, mut producer) = streaming(5_000);
    assert!(!controller.finalize_streaming_natural_end());
    drain_to_natural_end(&mut controller, &mut producer);
    controller.dsp_pending = true;
    assert!(!controller.finalize_streaming_natural_end());
    assert_eq!(stored_duration_ms(&controller), 5_000);
    controller.dsp_pending = false;
    assert!(controller.finalize_streaming_natural_end());
}

#[test]
fn natural_end_publishes_the_rendered_duration_and_stops_in_one_snapshot() {
    let (mut controller, mut producer) = streaming(5_000);
    drain_to_natural_end(&mut controller, &mut producer);
    let snapshot = controller.snapshot();
    assert_eq!(snapshot.duration_ms, Some(1_000));
    assert_eq!(snapshot.position_ms, 1_000);
    assert!(!snapshot.is_playing);
    assert_eq!(stored_duration_ms(&controller), 1_000);
}

#[test]
fn a_seek_back_from_a_natural_end_leaves_the_terminal_state() {
    let (mut controller, mut producer) = streaming(5_000);
    drain_to_natural_end(&mut controller, &mut producer);
    assert!(controller.finalize_streaming_natural_end());
    controller.seek(0, 0).unwrap();
    assert!(!controller.finalize_streaming_natural_end());
    let snapshot = controller.snapshot();
    assert_eq!(snapshot.position_ms, 0);
    assert_eq!(snapshot.duration_ms, Some(1_000));
}

#[test]
fn an_open_stream_keeps_the_longest_duration_it_has_shown() {
    let (mut controller, _producer) = streaming(1_000);
    set_position_ms(&mut controller, 2_000);
    assert_eq!(controller.snapshot().duration_ms, Some(2_001));
    assert_eq!(stored_duration_ms(&controller), 2_001);

    set_position_ms(&mut controller, 500);
    let snapshot = controller.snapshot();
    assert_eq!(snapshot.duration_ms, Some(2_001));
    assert_eq!(snapshot.position_ms, 500);
}

#[test]
fn a_seek_may_target_audio_rendered_past_the_estimate() {
    let (mut controller, _producer) = streaming(1_000);
    set_position_ms(&mut controller, 2_000);
    controller.seek(1_500, 0).unwrap();
    let track = controller.current_track.as_ref().unwrap();
    assert_eq!(track.render_frame, 1_500 * u64::from(RATE) / 1000);
    let request = track.streaming.as_ref().unwrap().consumers()[0]
        .seek_target()
        .load(Ordering::Acquire);
    assert_eq!(request, (1_500 * u64::from(RATE) / 1000) as i64);
}

#[test]
fn a_seek_past_every_known_bound_stops_at_the_rendered_position() {
    let (mut controller, _producer) = streaming(1_000);
    set_position_ms(&mut controller, 2_000);
    controller.seek(60_000, 0).unwrap();
    assert_eq!(
        controller.current_track.as_ref().unwrap().render_frame,
        2_000 * u64::from(RATE) / 1000
    );
}
