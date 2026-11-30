use super::*;
use crate::audio::{
    decode::decode_bytes,
    dynamic_stems::{spawn_dynamic_stem_decoders, PreviewStemChannel, PreviewStemRole},
    streaming::{ring_capacity, AudioConsumer, SeekTarget, StreamingTrack},
};
use std::{sync::mpsc, time::Instant};

// Generated with ffmpeg's aevalsrc: two chirps, 44.1 kHz, 12 s, libvorbis -q:a 3.
const SEEK_OGG: &[u8] = include_bytes!("../../../tests/fixtures/audio/seek.ogg");

fn pages(bytes: &[u8]) -> Vec<usize> {
    let mut offsets = Vec::new();
    let mut pos = 0;
    while pos < bytes.len() {
        assert_eq!(&bytes[pos..pos + 4], b"OggS");
        offsets.push(pos);
        let segments = bytes[pos + 26] as usize;
        let payload: usize = bytes[pos + 27..pos + 27 + segments]
            .iter()
            .map(|n| *n as usize)
            .sum();
        pos += 27 + segments + payload;
    }
    offsets
}

fn wait_until(mut ready: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(2);
    while !ready() {
        assert!(Instant::now() < deadline, "decoder did not make progress");
        thread::sleep(Duration::from_millis(1));
    }
}

fn seek_and_read(consumer: &mut AudioConsumer, frame: usize) -> Vec<f32> {
    consumer
        .seek_target()
        .store(frame as i64, Ordering::Release);
    wait_until(|| {
        if consumer.needs_flush() {
            consumer.acknowledge_flush();
        }
        consumer.seek_target().load(Ordering::Acquire) == SeekTarget::NONE
            && consumer.is_above_high_water()
    });
    let mut samples = vec![0.0; 4096];
    assert_eq!(consumer.pop_samples(&mut samples), samples.len());
    samples
}

fn assert_audio(samples: &[f32], reference: &[f32], frame: usize) {
    let expected = &reference[frame * 2..frame * 2 + samples.len()];
    let max_error = samples
        .iter()
        .zip(expected)
        .map(|(a, b)| (a - b).abs())
        .fold(0.0f32, f32::max);
    assert!(max_error < 1e-5, "frame {frame}, max error {max_error}");
}

#[test]
fn dynamic_ogg_starts_before_tail_and_seeks_before_and_after_eof() {
    let reference = decode_bytes(SEEK_OGG.to_vec(), "ogg").unwrap().samples;
    let offsets = pages(SEEK_OGG);
    let cut = offsets[7]; // About five seconds of complete audio pages.
    let root = TempDir::new().unwrap();
    let session = session(&root, &[spec(2, SEEK_OGG.len())], always());
    let mut demuxer = MuxDemuxer::new(Arc::clone(&session)).unwrap();
    demuxer
        .push(&directory(&[(2, SEEK_OGG.len() as u32)]))
        .unwrap();
    demuxer.push(&chunk(2, 0, &SEEK_OGG[..cut])).unwrap();
    let sources = session
        .sources()
        .unwrap()
        .into_iter()
        .map(|(_, source)| {
            (
                PreviewStemChannel::new("music", PreviewStemRole::Accompaniment, None),
                source,
            )
        })
        .collect();
    let (tx, rx) = mpsc::channel();
    let starter = thread::spawn(move || {
        tx.send(spawn_dynamic_stem_decoders(sources, Arc::new(|| true)))
            .unwrap()
    });
    let result = match rx.recv_timeout(Duration::from_secs(1)) {
        Ok(result) => result.unwrap(),
        Err(error) => {
            session.cleanup();
            starter.join().unwrap();
            panic!("startup waited for withheld Ogg tail: {error}");
        }
    };
    starter.join().unwrap();
    let StreamingTrack::DynamicStems { mut consumers, .. } = result.track else {
        panic!()
    };
    let consumer = &mut consumers[0];
    wait_until(|| consumer.available_samples() == ring_capacity(44_100, 2));
    assert!(!consumer.is_eof());
    let mut initial = vec![0.0; 4096];
    consumer.pop_samples(&mut initial);
    assert_audio(&initial, &reference, 0);
    // Every seek starts with a full ring, including the full-ring push loop.
    wait_until(|| consumer.available_samples() == ring_capacity(44_100, 2));
    assert_audio(&seek_and_read(consumer, 112_345), &reference, 112_345);
    assert_audio(&seek_and_read(consumer, 12_345), &reference, 12_345);

    // An unbuffered seek cannot clear the barrier until the gated pages arrive.
    consumer.seek_target().store(310_123, Ordering::Release);
    thread::sleep(Duration::from_millis(100));
    if consumer.needs_flush() {
        consumer.acknowledge_flush();
    }
    assert!(!consumer.is_above_high_water());
    demuxer
        .push(&chunk(2, cut as u32, &SEEK_OGG[cut..]))
        .unwrap();
    demuxer.finish().unwrap();
    wait_until(|| {
        if consumer.needs_flush() {
            consumer.acknowledge_flush();
        }
        consumer.seek_target().load(Ordering::Acquire) == SeekTarget::NONE
            && consumer.is_above_high_water()
    });
    consumer.pop_samples(&mut initial);
    assert_audio(&initial, &reference, 310_123);
    // Reopen after EOF must discover the tail and support native Ogg seeking.
    assert_audio(&seek_and_read(consumer, 45_678), &reference, 45_678);
    assert_audio(&seek_and_read(consumer, 220_123), &reference, 220_123);
    drop(consumers);
    session.cleanup();
    for handle in result.decode_handles {
        handle.join().unwrap().unwrap();
    }
}

#[test]
fn reopening_completed_ogg_upgrades_to_native_seeking() {
    let root = TempDir::new().unwrap();
    let session = session(&root, &[spec(2, SEEK_OGG.len())], always());
    let mut demuxer = MuxDemuxer::new(Arc::clone(&session)).unwrap();
    let cut = pages(SEEK_OGG)[7];
    demuxer
        .push(&directory(&[(2, SEEK_OGG.len() as u32)]))
        .unwrap();
    demuxer.push(&chunk(2, 0, &SEEK_OGG[..cut])).unwrap();
    let (_, source) = session.sources().unwrap().remove(0);
    let mut format = symphonia::default::get_probe()
        .probe(
            &Hint::new(),
            MediaSourceStream::new(source, Default::default()),
            FormatOptions::default(),
            MetadataOptions::default(),
        )
        .unwrap();
    let track_id = format.default_track(TrackType::Audio).unwrap().id;
    let target = || SeekTo::Timestamp {
        track_id,
        ts: Timestamp::new(45_678),
    };
    assert!(
        format.seek(SeekMode::Accurate, target()).is_err(),
        "initial Ogg has no end bound"
    );
    demuxer
        .push(&chunk(2, cut as u32, &SEEK_OGG[cut..]))
        .unwrap();
    demuxer.finish().unwrap();
    // The existing reader retains its unknown bound even after bytes arrive.
    assert!(format.seek(SeekMode::Accurate, target()).is_err());
    let mut source = format.into_inner();
    assert_eq!(source.byte_len(), Some(SEEK_OGG.len() as u64));
    source.seek(SeekFrom::Start(0)).unwrap();
    let mut format = symphonia::default::get_probe()
        .probe(
            &Hint::new(),
            source,
            FormatOptions::default(),
            MetadataOptions::default(),
        )
        .unwrap();
    assert!(format
        .default_track(TrackType::Audio)
        .unwrap()
        .num_frames
        .is_some());
    format.seek(SeekMode::Accurate, target()).unwrap();
}

#[test]
fn real_ogg_mid_page_cancel_and_cleanup_join_in_under_one_second() {
    for cleanup in [false, true] {
        let alive_flag = Arc::new(AtomicBool::new(true));
        let flag = Arc::clone(&alive_flag);
        let root = TempDir::new().unwrap();
        let session = session(
            &root,
            &[spec(2, SEEK_OGG.len())],
            Arc::new(move || flag.load(Ordering::Acquire)),
        );
        let offsets = pages(SEEK_OGG);
        let cut = offsets[4] + 100;
        let mut demuxer = MuxDemuxer::new(Arc::clone(&session)).unwrap();
        demuxer
            .push(&directory(&[(2, SEEK_OGG.len() as u32)]))
            .unwrap();
        demuxer.push(&chunk(2, 0, &SEEK_OGG[..cut])).unwrap();
        let (_, source) = session.sources().unwrap().remove(0);
        let (progress_tx, progress_rx) = mpsc::channel();
        let (done_tx, done_rx) = mpsc::channel();
        let handle = thread::spawn(move || {
            let result = (|| {
                let mut format = symphonia::default::get_probe().probe(
                    &Hint::new(),
                    MediaSourceStream::new(source, Default::default()),
                    FormatOptions::default(),
                    MetadataOptions::default(),
                )?;
                let track = format.default_track(TrackType::Audio).unwrap();
                let mut decoder = symphonia::default::get_codecs().make_audio_decoder(
                    track.codec_params.as_ref().unwrap().audio().unwrap(),
                    &AudioDecoderOptions::default(),
                )?;
                while let Some(packet) = format.next_packet()? {
                    decoder.decode(&packet)?;
                    let _ = progress_tx.send(());
                }
                Ok::<_, symphonia::core::errors::Error>(())
            })();
            done_tx.send(result.is_err()).unwrap();
        });
        if progress_rx.recv_timeout(Duration::from_secs(1)).is_err() {
            session.cleanup();
            panic!("real Ogg probe waited for the withheld tail");
        }
        thread::sleep(Duration::from_millis(50));
        assert!(
            done_rx.try_recv().is_err(),
            "decoder must be blocked mid-page"
        );
        let start = Instant::now();
        if cleanup {
            session.cleanup();
        } else {
            alive_flag.store(false, Ordering::Release);
        }
        assert!(done_rx.recv_timeout(Duration::from_millis(900)).unwrap());
        handle.join().unwrap();
        assert!(start.elapsed() < Duration::from_secs(1));
        eprintln!(
            "Ogg mid-page {} and join: {:?}",
            if cleanup { "cleanup" } else { "cancel" },
            start.elapsed()
        );
    }
}
