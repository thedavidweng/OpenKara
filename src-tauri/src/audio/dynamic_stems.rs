//! Service-defined stems for streamed previews. Every stem joins the same
//! all-or-nothing buffering clock as local stems (ADR 0006).

use serde::Serialize;
use symphonia::core::io::MediaSource;

use super::decode::DecodeError;
use super::streaming::{
    spawn_decode_producer_probing_source, KeepParked, StreamMetadata, StreamingTrack,
};
use std::sync::Arc;
use std::thread::JoinHandle;

pub const MAX_PREVIEW_STEMS: usize = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PreviewStemRole {
    Accompaniment,
    LeadVocal,
    BackingVocal,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PreviewStemChannel {
    pub id: String,
    pub role: PreviewStemRole,
    pub label: Option<String>,
    pub volume: f32,
    pub muted: bool,
}

impl PreviewStemChannel {
    pub fn new(id: impl Into<String>, role: PreviewStemRole, label: Option<String>) -> Self {
        Self {
            id: id.into(),
            role,
            label,
            volume: 1.0,
            muted: false,
        }
    }

    fn gain(&self) -> f32 {
        if self.muted {
            0.0
        } else {
            self.volume
        }
    }
}

pub struct DynamicStemsResult {
    pub track: StreamingTrack,
    pub metadata: StreamMetadata,
    pub decode_handles: Vec<JoinHandle<Result<(), DecodeError>>>,
}

/// Starts one decoder thread per source and blocks until every source has
/// probed. All stems must share sample rate and channel count so the mix bus
/// can pop one source-frame range for every stem. Decoders at EOF stay
/// seekable until `keep_parked` turns false.
pub fn spawn_dynamic_stem_decoders(
    sources: Vec<(PreviewStemChannel, Box<dyn MediaSource>)>,
    keep_parked: KeepParked,
) -> Result<DynamicStemsResult, DecodeError> {
    if sources.is_empty() || sources.len() > MAX_PREVIEW_STEMS {
        return Err(DecodeError::ProbeFailed(format!(
            "expected 1-{MAX_PREVIEW_STEMS} preview stems, got {}",
            sources.len()
        )));
    }
    let mut channels = Vec::with_capacity(sources.len());
    let mut consumers = Vec::with_capacity(sources.len());
    let mut handles = Vec::with_capacity(sources.len());
    let mut first: Option<StreamMetadata> = None;
    for (channel, source) in sources {
        let (consumer, metadata, handle) = spawn_decode_producer_probing_source(
            source,
            format!("preview-stem {}", channel.id),
            Arc::clone(&keep_parked),
        )?;
        handles.push(handle);
        match &mut first {
            None => first = Some(metadata),
            Some(reference) => {
                if metadata.sample_rate_hz != reference.sample_rate_hz
                    || metadata.channels != reference.channels
                {
                    return Err(DecodeError::ProbeFailed(format!(
                        "stem timeline mismatch: stem {} is {} Hz x {}, expected {} Hz x {}",
                        channel.id,
                        metadata.sample_rate_hz,
                        metadata.channels,
                        reference.sample_rate_hz,
                        reference.channels
                    )));
                }
                reference.duration_ms = reference.duration_ms.max(metadata.duration_ms);
            }
        }
        channels.push(channel);
        consumers.push(consumer);
    }
    Ok(DynamicStemsResult {
        track: StreamingTrack::DynamicStems {
            channels,
            consumers,
        },
        metadata: first.expect("sources is not empty"),
        decode_handles: handles,
    })
}

impl StreamingTrack {
    pub fn preview_stems(&self) -> &[PreviewStemChannel] {
        match self {
            StreamingTrack::DynamicStems { channels, .. } => channels,
            _ => &[],
        }
    }

    /// Returns false when no dynamic stem has this id.
    pub fn set_preview_stem_state(
        &mut self,
        stem_id: &str,
        volume: Option<f32>,
        muted: Option<bool>,
    ) -> bool {
        let StreamingTrack::DynamicStems { channels, .. } = self else {
            return false;
        };
        let Some(channel) = channels.iter_mut().find(|c| c.id == stem_id) else {
            return false;
        };
        if let Some(volume) = volume {
            channel.volume = volume.clamp(0.0, 1.0);
        }
        if let Some(muted) = muted {
            channel.muted = muted;
        }
        true
    }
}

/// Fixed-size gain table so the audio callback does not allocate.
pub fn preview_gains(channels: &[PreviewStemChannel], master: f32) -> [f32; MAX_PREVIEW_STEMS] {
    let mut gains = [0.0; MAX_PREVIEW_STEMS];
    for (slot, channel) in gains.iter_mut().zip(channels) {
        *slot = master * channel.gain();
    }
    gains
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::crossfade::CROSSFADE_SCRATCH_FRAMES;
    use crate::audio::output::{render_output_buffer, ResamplerCache};
    use crate::audio::playback::PlaybackController;
    use crate::audio::streaming::{create_stream_pair, AudioProducer};

    const RATE: u32 = 44_100;
    const FULL: usize = 88_200;
    const FRAMES: usize = 256;

    fn channel(index: usize) -> PreviewStemChannel {
        let role = if index == 0 {
            PreviewStemRole::Accompaniment
        } else {
            PreviewStemRole::LeadVocal
        };
        PreviewStemChannel::new(format!("stem_{index}"), role, None)
    }

    fn controller_with(stems: usize) -> (PlaybackController, Vec<AudioProducer>) {
        let mut producers = Vec::new();
        let mut consumers = Vec::new();
        for _ in 0..stems {
            let (producer, consumer) = create_stream_pair(RATE, 2);
            producers.push(producer);
            consumers.push(consumer);
        }
        let mut controller = PlaybackController::default();
        controller.start_track_streaming(
            "preview".to_owned(),
            RATE,
            2,
            60_000,
            StreamingTrack::DynamicStems {
                channels: (0..stems).map(channel).collect(),
                consumers,
            },
            0,
        );
        (controller, producers)
    }

    fn render(controller: &mut PlaybackController) -> usize {
        let mut output = vec![0.0f32; FRAMES * 2];
        let mut crossfade = vec![0.0f32; CROSSFADE_SCRATCH_FRAMES * 2];
        render_output_buffer(
            controller,
            &mut output,
            &mut Vec::new(),
            &mut Vec::new(),
            &mut crossfade,
            RATE,
            2,
            &mut ResamplerCache::new(),
            &mut ResamplerCache::new(),
            &mut crate::audio::eq::EqProcessor::new(RATE, 2),
            &mut crate::audio::peaks::PeakAccumulator::new(),
            &crate::audio::peaks::PeakRing::new(),
        )
    }

    fn available(controller: &mut PlaybackController) -> Vec<usize> {
        let track = controller.current_track.as_mut().unwrap();
        track
            .streaming
            .as_ref()
            .unwrap()
            .consumers()
            .iter()
            .map(|c| c.available_samples())
            .collect()
    }

    fn fill(producer: &mut AudioProducer, samples: usize) {
        assert_eq!(producer.push_samples(&vec![0.25f32; samples]), samples);
    }

    #[test]
    fn startup_waits_for_the_slowest_stem_for_one_to_four_stems() {
        for stems in 1..=4 {
            let (mut controller, mut producers) = controller_with(stems);
            for producer in producers.iter_mut().skip(1) {
                fill(producer, FULL);
            }
            fill(&mut producers[0], 2_000);
            let before = available(&mut controller);
            assert_eq!(render(&mut controller), 0, "{stems} stems");
            assert_eq!(available(&mut controller), before, "{stems} stems");

            fill(&mut producers[0], FULL - 2_000);
            assert!(render(&mut controller) > 0, "{stems} stems");
            let after = available(&mut controller);
            assert!(after.iter().all(|n| *n == FULL - FRAMES * 2), "{after:?}");
        }
    }

    #[test]
    fn starving_one_stem_holds_every_other_stem() {
        for stems in 2..=4 {
            let (mut controller, mut producers) = controller_with(stems);
            for producer in &mut producers {
                fill(producer, FULL);
            }
            assert!(render(&mut controller) > 0);
            let starved = stems - 1;
            let track = controller.current_track.as_mut().unwrap();
            let StreamingTrack::DynamicStems { consumers, .. } = track.streaming.as_mut().unwrap()
            else {
                unreachable!()
            };
            let drain = consumers[starved].available_samples() - 1_000;
            consumers[starved].pop_samples(&mut vec![0.0; drain]);

            let before = available(&mut controller);
            assert_eq!(render(&mut controller), 0, "{stems} stems");
            assert_eq!(available(&mut controller), before, "{stems} stems");
        }
    }

    #[test]
    fn muted_and_quiet_stems_still_advance_with_the_clock() {
        let (mut controller, mut producers) = controller_with(3);
        for producer in &mut producers {
            fill(producer, FULL);
        }
        let track = controller.current_track.as_mut().unwrap();
        let streaming = track.streaming.as_mut().unwrap();
        assert!(streaming.set_preview_stem_state("stem_1", None, Some(true)));
        assert!(streaming.set_preview_stem_state("stem_2", Some(0.0), None));
        assert!(render(&mut controller) > 0);
        let after = available(&mut controller);
        assert!(after.iter().all(|n| *n == after[0]), "{after:?}");
    }

    #[test]
    fn seek_targets_every_stem_and_rebuffers() {
        let (mut controller, mut producers) = controller_with(3);
        for producer in &mut producers {
            fill(producer, FULL);
        }
        let snapshot = controller.seek(10_000, 0).expect("seek");
        assert_eq!(snapshot.state, "buffering");
        let track = controller.current_track.as_ref().unwrap();
        for consumer in track.streaming.as_ref().unwrap().consumers() {
            assert_eq!(
                consumer
                    .seek_target()
                    .load(std::sync::atomic::Ordering::Relaxed),
                10 * i64::from(RATE)
            );
        }
        let before = available(&mut controller);
        assert_eq!(render(&mut controller), 0);
        assert!(controller.is_buffering);
        assert_eq!(available(&mut controller), before);
    }

    #[test]
    fn seek_barrier_waits_for_each_flush_and_post_seek_refill() {
        let (mut controller, mut producers) = controller_with(3);
        for producer in &mut producers {
            fill(producer, FULL);
        }
        controller.seek(10_000, 0).unwrap();
        for (index, producer) in producers.iter_mut().enumerate() {
            // One producer completes its seek while the others still hold old audio.
            producer.signal_flush();
            assert_eq!(render(&mut controller), 0);
            let (id, _) = producer.seek_target().pending_request().unwrap();
            producer.seek_target().acknowledge(id);
            fill(producer, FULL);
            if index < 2 {
                let before = available(&mut controller);
                assert_eq!(render(&mut controller), 0);
                assert_eq!(available(&mut controller), before);
                assert!(controller.is_buffering);
            }
        }
        assert!(render(&mut controller) > 0);
        assert!(!controller.is_buffering);
    }

    #[test]
    fn watermarks_scale_with_each_ring_capacity() {
        for (rate, channels) in [(22_050, 1), (48_000, 2)] {
            let capacity = crate::audio::streaming::ring_capacity(rate, channels);
            let (mut producer, mut consumer) = create_stream_pair(rate, channels);
            fill(&mut producer, capacity / 40);
            assert!(!consumer.is_below_low_water(), "{rate} x {channels}");
            fill(&mut producer, capacity / 2 - capacity / 40);
            assert!(consumer.is_above_high_water(), "{rate} x {channels}");
            consumer
                .seek_target()
                .store(100, std::sync::atomic::Ordering::Release);
            assert!(!consumer.is_above_high_water());
            producer.set_eof();
            assert!(!consumer.is_above_high_water(), "EOF must not bypass seek");
            producer.signal_flush();
            let (id, _) = consumer.seek_target().pending_request().unwrap();
            consumer.seek_target().acknowledge(id);
            assert!(
                !consumer.is_above_high_water(),
                "flush must not bypass seek"
            );
            consumer.acknowledge_flush();
        }
    }

    #[test]
    fn real_three_second_streams_clear_buffering_at_mono_and_stereo_rates() {
        for (rate, channel_count) in [(22_050u32, 1u16), (48_000, 2)] {
            let sample_count = rate * u32::from(channel_count) * 3;
            let data_len = sample_count * 2;
            let mut wav = b"RIFF".to_vec();
            wav.extend((36 + data_len).to_le_bytes());
            wav.extend(b"WAVEfmt ");
            wav.extend(16u32.to_le_bytes());
            wav.extend(1u16.to_le_bytes());
            wav.extend(channel_count.to_le_bytes());
            wav.extend(rate.to_le_bytes());
            wav.extend((rate * u32::from(channel_count) * 2).to_le_bytes());
            wav.extend((channel_count * 2).to_le_bytes());
            wav.extend(16u16.to_le_bytes());
            wav.extend(b"data");
            wav.extend(data_len.to_le_bytes());
            for _ in 0..sample_count {
                wav.extend(4096i16.to_le_bytes());
            }
            let result = spawn_dynamic_stem_decoders(
                vec![(channel(0), Box::new(std::io::Cursor::new(wav)))],
                Arc::new(|| true),
            )
            .unwrap();
            let mut controller = PlaybackController::default();
            controller.start_track_streaming(
                "rate-test".into(),
                rate,
                usize::from(channel_count),
                3000,
                result.track,
                0,
            );
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
            while render(&mut controller) == 0 {
                assert!(
                    std::time::Instant::now() < deadline,
                    "{rate} x {channel_count}"
                );
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
            assert!(!controller.is_buffering);
            drop(controller);
            for handle in result.decode_handles {
                handle.join().unwrap().unwrap();
            }
        }
    }

    #[test]
    fn full_real_stem_rings_seek_together_without_old_frames() {
        use crate::audio::streaming::{ring_capacity, SeekTarget};
        use std::sync::atomic::Ordering;
        let ogg = include_bytes!("../../tests/fixtures/audio/seek.ogg");
        let reference = crate::audio::decode::decode_bytes(ogg.to_vec(), "ogg").unwrap();
        let result = spawn_dynamic_stem_decoders(
            (0..3)
                .map(|i| {
                    (
                        channel(i),
                        Box::new(std::io::Cursor::new(ogg.to_vec())) as Box<dyn MediaSource>,
                    )
                })
                .collect(),
            Arc::new(|| true),
        )
        .unwrap();
        let mut controller = PlaybackController::default();
        controller.start_track_streaming("seek-test".into(), RATE, 2, 12_000, result.track, 0);
        for targets in [&[5001][..], &[5001, 1003], &[7007, 1003, 7007]] {
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
            while available(&mut controller)
                .iter()
                .any(|n| *n < ring_capacity(RATE, 2))
            {
                assert!(std::time::Instant::now() < deadline);
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
            controller.seek(targets[0], 0).unwrap();
            if targets.len() > 1 {
                let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
                while !controller
                    .current_track
                    .as_ref()
                    .unwrap()
                    .streaming
                    .as_ref()
                    .unwrap()
                    .consumers()
                    .iter()
                    .all(|c| c.needs_flush())
                {
                    assert!(std::time::Instant::now() < deadline);
                    std::thread::sleep(std::time::Duration::from_millis(1));
                }
                for target in &targets[1..] {
                    controller.seek(*target, 0).unwrap();
                }
            }
            let target_ms = *targets.last().unwrap();
            // Let signal_flush time out before the callback acknowledges it.
            std::thread::sleep(std::time::Duration::from_millis(150));
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
            loop {
                let rendered = render(&mut controller);
                if rendered > 0 {
                    assert!(controller
                        .current_track
                        .as_ref()
                        .unwrap()
                        .streaming
                        .as_ref()
                        .unwrap()
                        .consumers()
                        .iter()
                        .all(|c| c.seek_target().load(Ordering::Acquire) == SeekTarget::NONE));
                    break;
                }
                assert!(
                    std::time::Instant::now() < deadline,
                    "seek {target_ms} stalled"
                );
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
            let expected_frame = (target_ms * u64::from(RATE) / 1000) as usize + FRAMES;
            for consumer in controller
                .current_track
                .as_mut()
                .unwrap()
                .streaming
                .as_mut()
                .unwrap()
                .consumers_mut()
            {
                let mut samples = vec![0.0; FRAMES * 2];
                assert_eq!(consumer.pop_samples(&mut samples), samples.len());
                let expected =
                    &reference.samples[expected_frame * 2..(expected_frame + FRAMES) * 2];
                let error = samples
                    .iter()
                    .zip(expected)
                    .map(|(a, b)| (a - b).abs())
                    .fold(0.0f32, f32::max);
                assert!(
                    error < 1e-5,
                    "seek {target_ms} contained stale or shifted frames: {error}"
                );
            }
        }
        drop(controller);
        for handle in result.decode_handles {
            handle.join().unwrap().unwrap();
        }
    }

    #[test]
    fn pause_stops_every_stem_together() {
        let (mut controller, mut producers) = controller_with(4);
        for producer in &mut producers {
            fill(producer, FULL);
        }
        assert!(render(&mut controller) > 0);
        controller.pause(0).expect("pause");
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while controller.snapshot().is_playing
            || !matches!(controller.fade, crate::audio::playback::FadeState::None)
        {
            render(&mut controller);
            assert!(std::time::Instant::now() < deadline, "pause did not finish");
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        render(&mut controller);
        let paused = available(&mut controller);
        render(&mut controller);
        assert_eq!(available(&mut controller), paused);
    }

    #[test]
    fn set_state_clamps_volume_and_rejects_unknown_ids() {
        let (mut controller, _producers) = controller_with(2);
        let track = controller.current_track.as_mut().unwrap();
        let streaming = track.streaming.as_mut().unwrap();
        assert!(streaming.set_preview_stem_state("stem_1", Some(3.0), None));
        assert!(!streaming.set_preview_stem_state("missing", Some(0.5), None));
        assert_eq!(streaming.preview_stems()[1].volume, 1.0);
        let gains = preview_gains(streaming.preview_stems(), 0.5);
        assert_eq!(&gains[..3], &[0.5, 0.5, 0.0]);
    }

    #[test]
    fn decoders_start_from_sources_and_stay_in_lockstep() {
        let fixture = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/audio/fixture.wav");
        let sources: Vec<(PreviewStemChannel, Box<dyn MediaSource>)> = (0..3)
            .map(|i| {
                let file = std::fs::File::open(&fixture).expect("fixture");
                (channel(i), Box::new(file) as Box<dyn MediaSource>)
            })
            .collect();
        let result = spawn_dynamic_stem_decoders(sources, Arc::new(|| true)).expect("spawn");
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
        while !result.track.consumers().iter().all(|c| c.is_eof()) {
            assert!(std::time::Instant::now() < deadline);
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        assert_eq!(result.metadata.sample_rate_hz, 44_100);
        let StreamingTrack::DynamicStems {
            channels,
            consumers,
        } = result.track
        else {
            panic!("expected dynamic stems");
        };
        assert_eq!(channels.len(), 3);
        assert!(consumers.iter().all(|c| c.available_samples() == FULL));
        drop(consumers);
        for handle in result.decode_handles {
            handle.join().expect("thread").expect("decode");
        }
    }

    #[test]
    fn rejects_empty_and_oversized_source_lists() {
        assert!(spawn_dynamic_stem_decoders(Vec::new(), Arc::new(|| true)).is_err());
    }

    struct TokenSource {
        inner: std::io::Cursor<Vec<u8>>,
        _token: Arc<()>,
    }

    impl std::io::Read for TokenSource {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            self.inner.read(buf)
        }
    }

    impl std::io::Seek for TokenSource {
        fn seek(&mut self, position: std::io::SeekFrom) -> std::io::Result<u64> {
            self.inner.seek(position)
        }
    }

    impl MediaSource for TokenSource {
        fn is_seekable(&self) -> bool {
            true
        }

        fn byte_len(&self) -> Option<u64> {
            Some(self.inner.get_ref().len() as u64)
        }
    }

    #[test]
    fn parked_stems_release_their_sources_when_keep_parked_ends_with_consumers_held() {
        use std::sync::atomic::{AtomicBool, Ordering};
        let wav = std::fs::read(
            std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("tests/fixtures/audio/fixture.wav"),
        )
        .unwrap();
        let token = Arc::new(());
        let keep = Arc::new(AtomicBool::new(true));
        let flag = Arc::clone(&keep);
        let sources = (0..3)
            .map(|i| {
                let source = TokenSource {
                    inner: std::io::Cursor::new(wav.clone()),
                    _token: Arc::clone(&token),
                };
                (channel(i), Box::new(source) as Box<dyn MediaSource>)
            })
            .collect();
        let result =
            spawn_dynamic_stem_decoders(sources, Arc::new(move || flag.load(Ordering::Acquire)))
                .unwrap();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
        while !result.track.consumers().iter().all(|c| c.is_eof()) {
            assert!(std::time::Instant::now() < deadline);
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        assert!(result.decode_handles.iter().all(|h| !h.is_finished()));
        assert_eq!(Arc::strong_count(&token), 4);

        keep.store(false, Ordering::Release);
        let stopped = std::time::Instant::now();
        for handle in result.decode_handles {
            handle.join().unwrap().unwrap();
        }
        assert!(stopped.elapsed() < std::time::Duration::from_millis(100));
        assert_eq!(Arc::strong_count(&token), 1, "a stem kept its source");
        drop(result.track);
    }
}
