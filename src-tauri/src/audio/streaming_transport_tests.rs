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
fn pending_seek_is_not_a_drained_eof() {
    let (producer, consumer) = create_stream_pair(44_100, 2);
    producer.set_eof();
    consumer.seek_target().store(0, Ordering::Release);
    let track = StreamingTrack::Single { consumer };
    assert!(!track.all_eof_and_drained());
}
