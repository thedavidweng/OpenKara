use super::*;
use crate::audio::streaming::StreamingTrack;
use crate::catalog::PreviewStemRole;
use std::{
    collections::VecDeque,
    io::{Read, Write},
    net::TcpListener,
    sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering},
        Mutex,
    },
    thread::JoinHandle,
    time::Instant,
};
use symphonia::core::io::MediaSource;

const OGG: &[u8] = include_bytes!("../../../tests/fixtures/audio/fixture.ogg");
const MAGIC: [u8; 4] = [0x01, 0xCE, 0xD7, 2];

#[test]
fn session_creation_preserves_concurrent_owners_and_ignores_stale_requests() {
    let root = tempfile::tempdir().unwrap();
    let active: Alive = Arc::new(|| true);
    let b = open_session(root.path(), 2, &[spec(2)], active.clone())
        .unwrap()
        .unwrap();
    let a = open_session(root.path(), 1, &[spec(2)], active)
        .unwrap()
        .unwrap();
    assert!(b.sources().is_ok());
    assert!(root.path().join("mux-2").is_dir());
    a.cleanup();
    assert!(root.path().join("mux-2").is_dir());
    let stale_root = root.path().join("stale");
    assert!(open_session(&stale_root, 3, &[spec(2)], Arc::new(|| false))
        .unwrap()
        .is_none());
    assert!(!stale_root.exists());
    b.cleanup();
}

fn spec(entry_id: u8) -> PreviewStemSpec {
    PreviewStemSpec {
        id: format!("stem_{entry_id}"),
        entry_id,
        role: PreviewStemRole::Accompaniment,
        label: None,
        file_extension: "ogg".into(),
        content_type: None,
        size_bytes: OGG.len() as u64,
    }
}

fn chunk(id: u8, offset: usize, payload: &[u8]) -> Vec<u8> {
    let mut bytes = vec![id];
    bytes.extend((payload.len() as u32).to_be_bytes());
    bytes.extend((offset as u32).to_be_bytes());
    bytes.extend(payload);
    bytes
}

fn container() -> Vec<u8> {
    let mut bytes = MAGIC.to_vec();
    for id in [2u8, 3] {
        bytes.push(id);
        bytes.extend((OGG.len() as u32).to_be_bytes());
    }
    let half = OGG.len() / 2;
    for (start, end) in [(0, half), (half, OGG.len())] {
        for id in [2u8, 3] {
            bytes.extend(chunk(id, start, &OGG[start..end]));
        }
    }
    bytes
}

#[derive(Clone, Copy)]
enum Step {
    Full,
    /// Close after this many body bytes.
    CutBody(usize),
    /// Close after this many bytes of the response head.
    CutHead(usize),
    Status(u16),
    /// Claim the body starts at offset 0 whatever was requested.
    WrongOffset,
    /// Send the head, then stall without a body.
    Stall,
}

struct Server {
    url: String,
    starts: Arc<Mutex<Vec<usize>>>,
    peak: Arc<AtomicUsize>,
}

fn serve(body: Vec<u8>, steps: Vec<Step>) -> Server {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let address = listener.local_addr().expect("address");
    let steps = Arc::new(Mutex::new(VecDeque::from(steps)));
    let starts = Arc::new(Mutex::new(Vec::new()));
    let active = Arc::new(AtomicUsize::new(0));
    let peak = Arc::new(AtomicUsize::new(0));
    let (recorded, concurrent, highest) =
        (Arc::clone(&starts), Arc::clone(&active), Arc::clone(&peak));
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { return };
            let now = concurrent.fetch_add(1, Ordering::SeqCst) + 1;
            highest.fetch_max(now, Ordering::SeqCst);
            let (body, steps, recorded, concurrent) = (
                body.clone(),
                Arc::clone(&steps),
                Arc::clone(&recorded),
                Arc::clone(&concurrent),
            );
            std::thread::spawn(move || {
                respond(&mut stream, &body, &steps, &recorded);
                let _ = stream.shutdown(std::net::Shutdown::Write);
                // The connection stays counted until the client closes it.
                let mut sink = [0u8; 64];
                while matches!(stream.read(&mut sink), Ok(n) if n > 0) {}
                concurrent.fetch_sub(1, Ordering::SeqCst);
            });
        }
    });
    Server {
        url: format!("http://{address}/c.mux"),
        starts,
        peak,
    }
}

fn respond(
    stream: &mut std::net::TcpStream,
    body: &[u8],
    steps: &Mutex<VecDeque<Step>>,
    recorded: &Mutex<Vec<usize>>,
) {
    let mut request = Vec::new();
    let mut byte = [0u8; 1];
    while !request.ends_with(b"\r\n\r\n") {
        match stream.read(&mut byte) {
            Ok(1) => request.push(byte[0]),
            _ => return,
        }
    }
    let text = String::from_utf8_lossy(&request).to_ascii_lowercase();
    let start = text
        .lines()
        .find_map(|line| line.strip_prefix("range: bytes="))
        .and_then(|value| value.split('-').next()?.trim().parse::<usize>().ok())
        .unwrap_or(0);
    recorded.lock().unwrap().push(start);
    let step = steps.lock().unwrap().pop_front().unwrap_or(Step::Full);
    if let Step::Status(status) = step {
        let _ = stream.write_all(
            format!("HTTP/1.1 {status} X\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                .as_bytes(),
        );
        return;
    }
    let from = if matches!(step, Step::WrongOffset) {
        0
    } else {
        start
    };
    let part = &body[from..];
    let head = format!(
        "HTTP/1.1 206 Partial Content\r\nContent-Range: bytes {from}-{}/{}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len() - 1,
        body.len(),
        part.len()
    );
    match step {
        Step::CutHead(len) => {
            let _ = stream.write_all(&head.as_bytes()[..len]);
        }
        Step::Stall => {
            let _ = stream.write_all(head.as_bytes());
            std::thread::sleep(Duration::from_secs(5));
        }
        Step::CutBody(len) => {
            let _ = stream.write_all(head.as_bytes());
            let _ = stream.write_all(&part[..len.min(part.len())]);
        }
        _ => {
            let _ = stream.write_all(head.as_bytes());
            let _ = stream.write_all(part);
        }
    }
}

struct Run {
    handle: JoinHandle<()>,
    live: Arc<AtomicBool>,
    failures: Arc<Mutex<Vec<String>>>,
    refreshes: Arc<AtomicUsize>,
    session: Arc<MuxSession>,
    dir: tempfile::TempDir,
}

fn start_worker(
    url: &str,
    size: Option<u64>,
    refresh_to: Option<(String, Vec<PreviewStemSpec>)>,
) -> Run {
    let dir = tempfile::tempdir().unwrap();
    let live = Arc::new(AtomicBool::new(true));
    let flag = Arc::clone(&live);
    let alive: Alive = Arc::new(move || flag.load(Ordering::SeqCst));
    let specs = vec![spec(2), spec(3)];
    let session = MuxSession::new(dir.path(), 1, &specs, Arc::clone(&alive)).unwrap();
    let demuxer = MuxDemuxer::new(Arc::clone(&session)).unwrap();
    let failures = Arc::new(Mutex::new(Vec::new()));
    let refreshes = Arc::new(AtomicUsize::new(0));
    let (counted, refresh_specs) = (Arc::clone(&refreshes), specs.clone());
    let refresh: Refresh = Box::new(move || {
        counted.fetch_add(1, Ordering::SeqCst);
        let (url, specs) = refresh_to
            .clone()
            .unwrap_or((String::new(), refresh_specs.clone()));
        Ok(Fresh {
            media: PreviewMedia::Http(url),
            specs,
            size,
        })
    });
    let recorded = Arc::clone(&failures);
    let worker = Worker {
        media: PreviewMedia::Http(url.to_owned()),
        size,
        specs,
        demuxer,
        session: Arc::clone(&session),
        alive,
        refresh,
        on_failure: Box::new(move |message| recorded.lock().unwrap().push(message)),
    };
    Run {
        handle: std::thread::spawn(move || worker.run()),
        live,
        failures,
        refreshes,
        session,
        dir,
    }
}

fn session_dir_exists(dir: &tempfile::TempDir) -> bool {
    dir.path().join("mux-1").exists()
}

fn read_all(mut source: Box<dyn MediaSource>) -> Vec<u8> {
    let mut out = Vec::new();
    source.read_to_end(&mut out).expect("stem bytes");
    out
}

fn stop(run: Run) {
    run.live.store(false, Ordering::SeqCst);
    run.handle.join().expect("worker stops");
    assert!(!run.dir.path().join("mux-1").exists());
}

#[test]
fn disconnects_resume_on_one_connection_at_a_time_and_stems_are_exact() {
    let body = container();
    let server = serve(
        body.clone(),
        vec![
            Step::CutBody(40),
            Step::CutHead(20),
            Step::CutBody(5000),
            Step::Full,
        ],
    );
    let run = start_worker(&server.url, Some(body.len() as u64), None);
    for (_, source) in run.session.sources().unwrap() {
        assert_eq!(read_all(source), OGG);
    }
    assert_eq!(*server.starts.lock().unwrap(), [0, 40, 40, 5040]);
    assert_eq!(server.peak.load(Ordering::SeqCst), 1);
    assert!(
        session_dir_exists(&run.dir),
        "a finished download keeps seekable stems"
    );
    assert!(run.failures.lock().unwrap().is_empty());
    stop(run);
}

#[test]
fn unknown_container_size_is_learned_from_the_response() {
    let body = container();
    let server = serve(body, vec![Step::CutBody(100)]);
    let run = start_worker(&server.url, None, None);
    for (_, source) in run.session.sources().unwrap() {
        assert_eq!(read_all(source), OGG);
    }
    stop(run);
}

#[test]
fn an_expired_link_refreshes_once_and_resumes_without_corruption() {
    let body = container();
    let first = serve(body.clone(), vec![Step::CutBody(300), Step::Status(403)]);
    let second = serve(body.clone(), vec![]);
    let run = start_worker(
        &first.url,
        Some(body.len() as u64),
        Some((second.url.clone(), vec![spec(2), spec(3)])),
    );
    for (_, source) in run.session.sources().unwrap() {
        assert_eq!(read_all(source), OGG);
    }
    assert_eq!(run.refreshes.load(Ordering::SeqCst), 1);
    assert_eq!(*second.starts.lock().unwrap(), [300]);
    assert_eq!(first.peak.load(Ordering::SeqCst), 1);
    stop(run);
}

#[test]
fn a_second_expiry_fails_cleanly_and_removes_the_session() {
    let body = container();
    let first = serve(body.clone(), vec![Step::Status(403)]);
    let second = serve(body.clone(), vec![Step::Status(410)]);
    let run = start_worker(
        &first.url,
        Some(body.len() as u64),
        Some((second.url.clone(), vec![spec(2), spec(3)])),
    );
    run.handle.join().expect("worker ends");
    assert_eq!(run.refreshes.load(Ordering::SeqCst), 1);
    assert_eq!(run.failures.lock().unwrap().len(), 1);
    assert!(!session_dir_exists(&run.dir));
}

#[test]
fn an_exhausted_retry_budget_fails_cleanly() {
    let body = container();
    let server = serve(body.clone(), vec![Step::Status(500); 3]);
    let run = start_worker(&server.url, Some(body.len() as u64), None);
    run.handle.join().expect("worker ends");
    assert_eq!(run.refreshes.load(Ordering::SeqCst), 0);
    assert_eq!(run.failures.lock().unwrap().len(), 1);
    assert!(!session_dir_exists(&run.dir));
}

#[test]
fn partial_bytes_do_not_reset_the_retry_budget() {
    let body = container();
    let server = serve(body.clone(), vec![Step::CutBody(1); 3]);
    let run = start_worker(&server.url, Some(body.len() as u64), None);
    run.handle.join().expect("worker ends");
    assert_eq!(*server.starts.lock().unwrap(), [0, 1, 2]);
    assert_eq!(run.failures.lock().unwrap().len(), 1);
    assert!(!session_dir_exists(&run.dir));
}

#[test]
fn an_incompatible_refresh_fails_instead_of_playing_different_stems() {
    let body = container();
    let server = serve(body.clone(), vec![Step::Status(410)]);
    let mut changed = spec(3);
    changed.size_bytes += 1;
    let run = start_worker(
        &server.url,
        Some(body.len() as u64),
        Some((server.url.clone(), vec![spec(2), changed])),
    );
    run.handle.join().expect("worker ends");
    assert_eq!(run.failures.lock().unwrap().len(), 1);
    assert!(!session_dir_exists(&run.dir));
}

#[test]
fn a_resume_at_the_wrong_offset_is_rejected() {
    let body = container();
    let server = serve(body.clone(), vec![Step::CutBody(200), Step::WrongOffset]);
    let run = start_worker(&server.url, Some(body.len() as u64), None);
    run.handle.join().expect("worker ends");
    assert_eq!(run.failures.lock().unwrap().len(), 1);
    assert!(!session_dir_exists(&run.dir));
}

#[test]
fn stopping_interrupts_a_stalled_download_and_a_blocked_reader() {
    let body = container();
    let server = serve(body.clone(), vec![Step::Stall]);
    let run = start_worker(&server.url, Some(body.len() as u64), None);
    let (_, mut source) = run.session.sources().unwrap().remove(0);
    let reader = std::thread::spawn(move || source.read(&mut [0u8; 16]));
    std::thread::sleep(Duration::from_millis(200));
    let stopped = Instant::now();
    run.live.store(false, Ordering::SeqCst);
    assert!(reader.join().unwrap().is_err());
    // The loopback Http test transport cannot interrupt a blocking read; the
    // host transport selects on liveness. The reader must still not wait.
    assert!(stopped.elapsed() < Duration::from_secs(2));
    run.handle.join().expect("worker ends");
    assert!(run.failures.lock().unwrap().is_empty());
    assert!(!session_dir_exists(&run.dir));
}

#[test]
fn dynamic_decoders_run_beside_a_resuming_download() {
    let body = container();
    let server = serve(body.clone(), vec![Step::CutBody(1000), Step::CutBody(7000)]);
    let run = start_worker(&server.url, Some(body.len() as u64), None);
    let channels = run
        .session
        .sources()
        .unwrap()
        .into_iter()
        .map(|(spec, source)| {
            (
                dynamic_stems::PreviewStemChannel::new(
                    spec.id,
                    dynamic_stems::PreviewStemRole::Accompaniment,
                    None,
                ),
                source,
            )
        })
        .collect();
    let stems = dynamic_stems::spawn_dynamic_stem_decoders(channels, Arc::new(|| true))
        .expect("probe while downloading");
    assert!(matches!(stems.track, StreamingTrack::DynamicStems { .. }));
    let deadline = std::time::Instant::now() + Duration::from_secs(3);
    while !stems.track.consumers().iter().all(|c| c.is_eof()) {
        assert!(std::time::Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(1));
    }
    drop(stems.track);
    for handle in stems.decode_handles {
        handle.join().expect("thread").expect("decoded every byte");
    }
    assert_eq!(server.peak.load(Ordering::SeqCst), 1);
    assert!(session_dir_exists(&run.dir));
    stop(run);
}
