use super::{
    preview_mux::{MuxDemuxer, MuxSession},
    preview_stream::Alive,
};
use crate::catalog::{PreviewStemRole, PreviewStemSpec};
use std::{
    io::{ErrorKind, Read, Seek, SeekFrom},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    thread,
    time::Duration,
};
use symphonia::core::{
    codecs::audio::AudioDecoderOptions,
    formats::{probe::Hint, FormatOptions, SeekMode, SeekTo, TrackType},
    io::{MediaSource, MediaSourceStream},
    meta::MetadataOptions,
    units::Timestamp,
};
use tempfile::TempDir;

const OGG: &[u8] = include_bytes!("../../../tests/fixtures/audio/fixture.ogg");
const MAGIC: [u8; 3] = [0x01, 0xCE, 0xD7];

fn spec(entry_id: u8, size: usize) -> PreviewStemSpec {
    PreviewStemSpec {
        id: format!("stem_{entry_id}"),
        entry_id,
        role: PreviewStemRole::Accompaniment,
        label: None,
        file_extension: "ogg".into(),
        content_type: None,
        size_bytes: size as u64,
    }
}

fn always() -> Alive {
    Arc::new(|| true)
}

fn directory(entries: &[(u8, u32)]) -> Vec<u8> {
    let mut bytes = MAGIC.to_vec();
    bytes.push(entries.len() as u8);
    for (id, total) in entries {
        bytes.push(*id);
        bytes.extend(total.to_be_bytes());
    }
    bytes
}

fn chunk(id: u8, offset: u32, payload: &[u8]) -> Vec<u8> {
    let mut bytes = vec![id];
    bytes.extend((payload.len() as u32).to_be_bytes());
    bytes.extend(offset.to_be_bytes());
    bytes.extend(payload);
    bytes
}

/// Two interleaved stems (2 and 3) plus a discarded entry 9.
fn container() -> Vec<u8> {
    let junk = vec![7u8; 300];
    let mut bytes = directory(&[(2, OGG.len() as u32), (9, 300), (3, OGG.len() as u32)]);
    let half = OGG.len() / 2;
    bytes.extend(chunk(2, 0, &OGG[..half]));
    bytes.extend(chunk(9, 0, &junk[..100]));
    bytes.extend(chunk(3, 0, &OGG[..half]));
    bytes.extend(chunk(9, 100, &junk[100..]));
    bytes.extend(chunk(2, half as u32, &OGG[half..]));
    bytes.extend(chunk(3, half as u32, &OGG[half..]));
    bytes
}

fn session(root: &TempDir, specs: &[PreviewStemSpec], alive: Alive) -> Arc<MuxSession> {
    MuxSession::new(root.path(), 1, specs, alive).unwrap()
}

fn two_specs() -> Vec<PreviewStemSpec> {
    vec![spec(2, OGG.len()), spec(3, OGG.len())]
}

fn feed_error(bytes: &[u8], specs: &[PreviewStemSpec]) -> String {
    let root = TempDir::new().unwrap();
    let session = session(&root, specs, always());
    let mut demuxer = MuxDemuxer::new(Arc::clone(&session)).unwrap();
    demuxer
        .push(bytes)
        .and_then(|()| demuxer.finish())
        .unwrap_err()
        .to_string()
}

fn read_all(mut source: Box<dyn MediaSource>) -> Vec<u8> {
    let mut out = Vec::new();
    source.read_to_end(&mut out).unwrap();
    out
}

#[test]
fn demuxes_at_every_split_size_and_discards_non_stems() {
    let bytes = container();
    for step in [1usize, 2, 3, 5, 8, 9, 10, 64, 4096, bytes.len()] {
        let root = TempDir::new().unwrap();
        let session = session(&root, &two_specs(), always());
        let mut demuxer = MuxDemuxer::new(Arc::clone(&session)).unwrap();
        for part in bytes.chunks(step) {
            demuxer.push(part).unwrap();
        }
        demuxer.finish().unwrap();
        let sources = session.sources().unwrap();
        assert_eq!(sources.len(), 2);
        for (_, source) in sources {
            assert_eq!(read_all(source), OGG, "step {step}");
        }
        let files = std::fs::read_dir(root.path().join("mux-1"))
            .unwrap()
            .count();
        assert_eq!(files, 2, "non-stem entry must not be persisted");
    }
}

#[test]
fn contract_helper_checks_exact_stem_payloads() {
    let expected = [(2, OGG.to_vec()), (3, OGG.to_vec())];
    super::assert_mux_demuxes_exactly(&container(), &two_specs(), &expected);
    let mut wrong = expected.clone();
    wrong[1].1[0] ^= 1;
    let mismatch = std::panic::catch_unwind(|| {
        super::assert_mux_demuxes_exactly(&container(), &two_specs(), &wrong)
    });
    assert!(mismatch.is_err());
}

#[test]
fn header_count_sets_directory_length_for_any_entry_count() {
    for count in [1u8, 12, 14] {
        let entries: Vec<(u8, u32)> = (0..count).map(|i| (i + 2, 3)).collect();
        let mut bytes = directory(&entries);
        for (id, _) in &entries {
            bytes.extend(chunk(*id, 0, b"abc"));
        }
        let root = TempDir::new().unwrap();
        let session = session(&root, &[spec(2, 3)], always());
        let mut demuxer = MuxDemuxer::new(Arc::clone(&session)).unwrap();
        demuxer.push(&bytes).unwrap();
        demuxer.finish().unwrap();
        let (_, source) = session.sources().unwrap().remove(0);
        assert_eq!(read_all(source), b"abc", "count {count}");
    }
}

#[test]
fn rejects_invalid_magic_zero_count_and_duplicate_entries() {
    let mut bytes = container();
    bytes[0] ^= 1;
    assert!(feed_error(&bytes, &two_specs()).contains("magic"));
    let mut empty = container();
    empty[3] = 0;
    assert!(feed_error(&empty, &two_specs()).contains("magic"));
    let mut duplicate = directory(&[(2, 3), (2, 3)]);
    duplicate.extend(chunk(2, 0, b"abc"));
    assert!(feed_error(&duplicate, &[spec(2, 3)]).contains("duplicate"));
}

#[test]
fn rejects_truncated_streams() {
    let bytes = container();
    for cut in [2, 4, 7, 12, 20, bytes.len() - 1] {
        let message = feed_error(&bytes[..cut], &two_specs());
        assert!(message.contains("truncated"), "cut {cut}: {message}");
    }
}

#[test]
fn rejects_bad_offsets_bounds_and_unknown_entries() {
    let dir = directory(&[(2, 4)]);
    let cases: [(Vec<u8>, &str); 4] = [
        ([dir.clone(), chunk(2, 1, b"ab")].concat(), "offset"),
        ([dir.clone(), chunk(2, 0, b"abcde")].concat(), "bounds"),
        (
            [dir.clone(), chunk(2, 0, b"ab"), chunk(2, 0, b"ab")].concat(),
            "offset",
        ),
        (
            [
                directory(&[(2, 4), (5, 1)]),
                chunk(5, 0, b"a"),
                chunk(7, 0, b"a"),
            ]
            .concat(),
            "unknown",
        ),
    ];
    for (bytes, expected) in cases {
        assert!(
            feed_error(&bytes, &[spec(2, 4)]).contains(expected),
            "{expected}"
        );
    }
}

#[test]
fn rejects_directory_that_disagrees_with_specs() {
    let mut size = directory(&[(2, 5)]);
    size.extend(chunk(2, 0, b"abcde"));
    assert!(feed_error(&size, &[spec(2, 4)]).contains("size"));
    let mut missing = directory(&[(9, 1)]);
    missing.extend(chunk(9, 0, b"a"));
    assert!(feed_error(&missing, &[spec(2, 1)]).contains("missing"));
}

#[test]
fn error_wakes_blocked_reader() {
    let root = TempDir::new().unwrap();
    let session = session(&root, &[spec(2, 4)], always());
    let (_, mut source) = session.sources().unwrap().remove(0);
    let reader = thread::spawn(move || source.read(&mut [0u8; 4]));
    thread::sleep(Duration::from_millis(50));
    let mut demuxer = MuxDemuxer::new(session).unwrap();
    assert!(demuxer.push(b"nope").is_err());
    assert!(reader.join().unwrap().is_err());
}

#[test]
fn finish_with_data_missing_reports_eof_to_blocked_reader() {
    let root = TempDir::new().unwrap();
    let session = session(&root, &[spec(2, 4)], always());
    let (_, mut source) = session.sources().unwrap().remove(0);
    let mut demuxer = MuxDemuxer::new(session).unwrap();
    assert!(demuxer.finish().is_err());
    assert!(source.read(&mut [0u8; 4]).is_err());
}

#[test]
fn reader_blocks_at_frontier_then_reads_arriving_bytes() {
    let root = TempDir::new().unwrap();
    let session = session(&root, &[spec(2, 6)], always());
    let (_, mut source) = session.sources().unwrap().remove(0);
    let reader = thread::spawn(move || {
        let mut out = [0u8; 6];
        source.read_exact(&mut out).unwrap();
        out
    });
    let mut demuxer = MuxDemuxer::new(session).unwrap();
    demuxer.push(&directory(&[(2, 6)])).unwrap();
    demuxer.push(&chunk(2, 0, b"abc")).unwrap();
    thread::sleep(Duration::from_millis(50));
    demuxer.push(&chunk(2, 3, b"def")).unwrap();
    assert_eq!(&reader.join().unwrap(), b"abcdef");
}

#[test]
fn seek_reports_length_and_blocks_for_unbuffered_bytes() {
    let root = TempDir::new().unwrap();
    let session = session(&root, &[spec(2, 6)], always());
    let (_, mut source) = session.sources().unwrap().remove(0);
    assert!(source.is_seekable());
    assert_eq!(source.byte_len(), None);
    assert_eq!(source.seek(SeekFrom::End(-2)).unwrap(), 4);
    assert!(source.seek(SeekFrom::Current(-5)).is_err());
    let reader = thread::spawn(move || {
        let mut out = [0u8; 2];
        source.read_exact(&mut out).unwrap();
        assert_eq!(source.seek(SeekFrom::Start(1)).unwrap(), 1);
        source.read_exact(&mut out).unwrap();
        out
    });
    let mut demuxer = MuxDemuxer::new(session).unwrap();
    demuxer.push(&directory(&[(2, 6)])).unwrap();
    demuxer.push(&chunk(2, 0, b"abcd")).unwrap();
    thread::sleep(Duration::from_millis(50));
    demuxer.push(&chunk(2, 4, b"ef")).unwrap();
    assert_eq!(&reader.join().unwrap(), b"bc");
}

#[test]
fn cancellation_interrupts_blocked_reader_promptly() {
    let alive_flag = Arc::new(AtomicBool::new(true));
    let flag = Arc::clone(&alive_flag);
    let alive: Alive = Arc::new(move || flag.load(Ordering::SeqCst));
    let root = TempDir::new().unwrap();
    let session = session(&root, &[spec(2, 6)], alive);
    let (_, mut source) = session.sources().unwrap().remove(0);
    let reader = thread::spawn(move || source.read(&mut [0u8; 1]).unwrap_err().kind());
    thread::sleep(Duration::from_millis(50));
    alive_flag.store(false, Ordering::SeqCst);
    assert_eq!(reader.join().unwrap(), ErrorKind::ConnectionAborted);
}

#[test]
fn ogg_length_is_unknown_until_the_stem_is_complete() {
    let root = TempDir::new().unwrap();
    let session = session(&root, &[spec(2, OGG.len())], always());
    let (_, source) = session.sources().unwrap().remove(0);
    assert_eq!(source.byte_len(), None);
    let mut demuxer = MuxDemuxer::new(session).unwrap();
    demuxer.push(&directory(&[(2, OGG.len() as u32)])).unwrap();
    demuxer.push(&chunk(2, 0, &OGG[..100])).unwrap();
    assert_eq!(source.byte_len(), None);
    demuxer.push(&chunk(2, 100, &OGG[100..])).unwrap();
    assert_eq!(source.byte_len(), Some(OGG.len() as u64));
}

#[path = "preview_mux_decode_tests.rs"]
mod decode_tests;

#[test]
fn dropping_one_source_keeps_the_download_usable() {
    let root = TempDir::new().unwrap();
    let session = session(&root, &two_specs(), always());
    let mut sources = session.sources().unwrap();
    drop(sources.remove(0));
    let mut demuxer = MuxDemuxer::new(Arc::clone(&session)).unwrap();
    demuxer.push(&container()).unwrap();
    demuxer.finish().unwrap();
    assert_eq!(read_all(sources.remove(0).1), OGG);
}

#[test]
fn cleanup_is_idempotent_and_drop_removes_directory() {
    let root = TempDir::new().unwrap();
    let session = session(&root, &two_specs(), always());
    let dir = root.path().join("mux-1");
    assert!(dir.exists());
    session.cleanup();
    session.cleanup();
    assert!(!dir.exists());
    let other = MuxSession::new(root.path(), 2, &two_specs(), always()).unwrap();
    let dir = root.path().join("mux-2");
    assert!(dir.exists());
    drop(other);
    assert!(!dir.exists());
}

#[test]
fn symphonia_decodes_and_seeks_streamed_ogg() {
    let root = TempDir::new().unwrap();
    let session = session(&root, &two_specs(), always());
    let (_, source) = session.sources().unwrap().remove(0);
    let feeder_session = Arc::clone(&session);
    let feeder = thread::spawn(move || {
        let mut demuxer = MuxDemuxer::new(feeder_session).unwrap();
        for part in container().chunks(700) {
            demuxer.push(part).unwrap();
            thread::sleep(Duration::from_millis(1));
        }
        demuxer.finish().unwrap();
    });
    let mut hint = Hint::new();
    hint.with_extension("ogg");
    let mut format = symphonia::default::get_probe()
        .probe(
            &hint,
            MediaSourceStream::new(source, Default::default()),
            FormatOptions::default(),
            MetadataOptions::default(),
        )
        .unwrap();
    let track = format.default_track(TrackType::Audio).unwrap();
    let track_id = track.id;
    let params = track.codec_params.as_ref().and_then(|p| p.audio()).unwrap();
    let mut decoder = symphonia::default::get_codecs()
        .make_audio_decoder(params, &AudioDecoderOptions::default())
        .unwrap();
    let mut frames = 0;
    while let Some(packet) = format.next_packet().unwrap() {
        frames += decoder.decode(&packet).unwrap().frames();
    }
    assert!(frames > 0);
    format
        .seek(
            SeekMode::Accurate,
            SeekTo::Timestamp {
                ts: Timestamp::ZERO,
                track_id,
            },
        )
        .unwrap();
    assert!(format.next_packet().unwrap().is_some());
    feeder.join().unwrap();
}
