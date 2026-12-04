use super::*;
use std::time::Instant;

fn wait_until(mut ready: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(3);
    while !ready() {
        assert!(Instant::now() < deadline, "decode transport stalled");
        std::thread::sleep(Duration::from_millis(1));
    }
}

fn fixture() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/audio/fixture.wav")
}

#[test]
fn overlapping_seek_during_flush_preserves_latest_request_including_aba() {
    let reference = super::super::decode::decode_file(&fixture()).unwrap();
    for count in [1, 3] {
        for requests in [vec![22_050], vec![22_050, 11_025]] {
            let mut consumers = Vec::new();
            let mut handles = Vec::new();
            let mut epochs = Vec::new();
            for _ in 0..count {
                let (mut producer, consumer) = create_stream_pair(44_100, 2);
                consumer.seek_target().store(11_025, Ordering::Release);
                epochs.push(Arc::clone(&producer.flush_epoch));
                handles.push(std::thread::spawn(move || {
                    decode_into_producer(&fixture(), &mut producer, 44_100, 2, &ProxyConfig::none())
                }));
                consumers.push(consumer);
            }
            wait_until(|| consumers.iter().all(AudioConsumer::needs_flush));
            for target in &requests {
                for consumer in &consumers {
                    consumer.seek_target().store(*target, Ordering::Release);
                }
            }
            wait_until(|| {
                for consumer in &mut consumers {
                    if consumer.needs_flush() {
                        consumer.acknowledge_flush();
                    }
                }
                consumers.iter().all(|c| c.is_eof() && !c.seek_pending())
            });
            let target = *requests.last().unwrap() as usize;
            for (consumer, epoch) in consumers.iter_mut().zip(&epochs) {
                assert!(epoch.load(Ordering::Acquire) >= 2, "new seek was erased");
                let mut samples = vec![0.0; consumer.available_samples()];
                consumer.pop_samples(&mut samples);
                assert_eq!(samples, reference.samples[target * 2..]);
            }
            drop(consumers);
            for handle in handles {
                handle.join().unwrap().unwrap();
            }
        }
    }
}

#[test]
fn eof_with_buffered_tail_can_seek_back_and_drop_without_hanging() {
    let reference = super::super::decode::decode_file(&fixture()).unwrap();
    let (mut consumer, _, handle) = spawn_decode_producer(&fixture()).unwrap();
    wait_until(|| consumer.is_eof());
    assert!(
        !handle.is_finished(),
        "EOF decoder must remain available for seeks"
    );
    assert_eq!(consumer.available_samples(), reference.samples.len());
    consumer.seek_target().store(22_050, Ordering::Release);
    wait_until(|| consumer.needs_flush());
    assert!(
        !consumer.is_eof(),
        "clear EOF before the flush can drain the tail"
    );
    consumer.acknowledge_flush();
    wait_until(|| consumer.is_eof() && !consumer.seek_pending());
    let mut output = vec![0.0; consumer.available_samples()];
    consumer.pop_samples(&mut output);
    assert_eq!(output, reference.samples[44_100..]);
    drop(consumer);
    wait_until(|| handle.is_finished());
    handle.join().unwrap().unwrap();
}

#[test]
fn stalled_seek_flush_releases_the_decoder() {
    let (consumer, _, handle) = spawn_decode_producer(&fixture()).unwrap();
    wait_until(|| consumer.is_eof());
    consumer.seek_target().store(22_050, Ordering::Release);
    wait_until(|| consumer.needs_flush());
    wait_until(|| handle.is_finished());
    assert!(matches!(
        handle.join().unwrap(),
        Err(DecodeError::DecodeFailed(_))
    ));
    assert!(consumer.needs_flush());
}

#[test]
fn pending_seek_is_not_a_drained_eof() {
    let (producer, consumer) = create_stream_pair(44_100, 2);
    producer.set_eof();
    consumer.seek_target().store(0, Ordering::Release);
    let track = StreamingTrack::Single { consumer };
    assert!(!track.all_eof_and_drained());
}

/// Holds a shared token so a test can see when the decode thread drops its source.
struct TokenSource {
    inner: std::io::Cursor<Vec<u8>>,
    _token: Arc<()>,
}

impl std::io::Read for TokenSource {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        self.inner.read(buf)
    }
}

impl Seek for TokenSource {
    fn seek(&mut self, position: SeekFrom) -> std::io::Result<u64> {
        self.inner.seek(position)
    }
}

impl symphonia::core::io::MediaSource for TokenSource {
    fn is_seekable(&self) -> bool {
        true
    }

    fn byte_len(&self) -> Option<u64> {
        Some(self.inner.get_ref().len() as u64)
    }
}

fn token_source(token: &Arc<()>) -> Box<TokenSource> {
    Box::new(TokenSource {
        inner: std::io::Cursor::new(std::fs::read(fixture()).unwrap()),
        _token: Arc::clone(token),
    })
}

fn flag_predicate(flag: &Arc<AtomicBool>) -> KeepParked {
    let flag = Arc::clone(flag);
    Arc::new(move || flag.load(Ordering::Acquire))
}

const PARKED_EXIT_BUDGET: Duration = Duration::from_millis(100);

#[test]
fn parked_eof_worker_stays_seekable_then_exits_and_drops_its_source_with_consumer_held() {
    let reference = super::super::decode::decode_file(&fixture()).unwrap();
    let metadata = probe_stream_metadata(&fixture()).unwrap();
    let token = Arc::new(());
    let keep = Arc::new(AtomicBool::new(true));
    let (mut consumer, handle) = spawn_decode_producer_from_source(
        token_source(&token),
        Some("wav"),
        &metadata,
        ProxyConfig::none(),
        flag_predicate(&keep),
    )
    .unwrap();
    wait_until(|| consumer.is_eof());
    assert!(!handle.is_finished());
    assert_eq!(Arc::strong_count(&token), 2);

    consumer.seek_target().store(22_050, Ordering::Release);
    wait_until(|| {
        if consumer.needs_flush() {
            consumer.acknowledge_flush();
        }
        consumer.is_eof() && !consumer.seek_pending()
    });
    let mut output = vec![0.0; consumer.available_samples()];
    consumer.pop_samples(&mut output);
    assert_eq!(output, reference.samples[44_100..]);
    assert!(!handle.is_finished(), "an active preview stays seekable");

    keep.store(false, Ordering::Release);
    let stopped = Instant::now();
    wait_until(|| handle.is_finished());
    assert!(
        stopped.elapsed() < PARKED_EXIT_BUDGET,
        "{:?}",
        stopped.elapsed()
    );
    handle.join().unwrap().unwrap();
    assert_eq!(Arc::strong_count(&token), 1, "the source was not released");
    drop(consumer);
}
