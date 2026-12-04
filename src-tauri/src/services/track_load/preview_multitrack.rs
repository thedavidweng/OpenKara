//! Multitrack preview runtime: one sequential `kit_mux_v1` download feeding
//! dynamic stem decoders.
//!
//! The download resumes on the same parser after a dropped connection and
//! re-resolves an expired link once, so the decoders never rebuild or reseek
//! and stems cannot drift. The session directory outlives the finished
//! download because decoders keep seeking in it; it is removed once the
//! preview stops.

use super::{
    super::{
        preview_mux::{MuxDemuxer, MuxSession},
        preview_stream::{Alive, PreviewMedia},
    },
    resolve_outcome, PreviewContext, PREVIEW_CACHE_DIR,
};
use crate::{
    audio::{
        coordinator::{PlaybackCommand, ReadyTrack},
        dynamic_stems::{self, PreviewStemChannel},
        error::PlaybackError,
    },
    catalog::{PreviewStemRole, PreviewStemSpec, ResolvedMultitrack, StreamingPreviewOutcome},
};
use std::{io, path::Path, sync::Arc, time::Duration};

#[cfg(test)]
#[path = "preview_multitrack_tests.rs"]
mod tests;

/// Consecutive connections without meaningful progress before the download fails.
const MAX_FAILURES: u32 = 3;
const MIN_RETRY_PROGRESS_BYTES: u64 = 1024;
const STEP: Duration = Duration::from_millis(25);

/// A re-resolved container that must describe the same bytes.
pub(super) struct Fresh {
    pub media: PreviewMedia,
    pub specs: Vec<PreviewStemSpec>,
    pub size: Option<u64>,
}

pub(super) type Refresh = Box<dyn FnMut() -> Result<Fresh, String> + Send>;

fn host_media<R: tauri::Runtime>(
    ctx: &PreviewContext<R>,
    resolved: &ResolvedMultitrack,
) -> PreviewMedia {
    PreviewMedia::Host {
        host: ctx.host.clone(),
        source_id: ctx.source_id.clone(),
        descriptor: resolved.container.descriptor.clone(),
        cancellation: ctx.cancellation.clone(),
    }
}

fn channel_role(role: PreviewStemRole) -> dynamic_stems::PreviewStemRole {
    match role {
        PreviewStemRole::Accompaniment => dynamic_stems::PreviewStemRole::Accompaniment,
        PreviewStemRole::LeadVocal => dynamic_stems::PreviewStemRole::LeadVocal,
        PreviewStemRole::BackingVocal => dynamic_stems::PreviewStemRole::BackingVocal,
    }
}

/// Download, probe and install a multitrack preview. On error the caller
/// reports the failed load; the preview is already cancelled.
pub(super) fn start<R: tauri::Runtime>(
    ctx: &PreviewContext<R>,
    resolved: ResolvedMultitrack,
) -> Result<(), PlaybackError> {
    let result = install(ctx, resolved);
    if result.is_err() {
        ctx.cancellation.cancel();
    }
    result
}

fn install<R: tauri::Runtime>(
    ctx: &PreviewContext<R>,
    resolved: ResolvedMultitrack,
) -> Result<(), PlaybackError> {
    if !ctx.is_active() {
        return Ok(());
    }
    let root = ctx.state.shell.app_data_dir.join(PREVIEW_CACHE_DIR);
    let internal =
        |error: io::Error| PlaybackError::Internal(format!("preview cache unavailable: {error}"));
    let Some(session) =
        open_session(&root, ctx.request.id(), &resolved.stems, ctx.alive()).map_err(internal)?
    else {
        return Ok(());
    };
    let demuxer = MuxDemuxer::new(Arc::clone(&session)).map_err(internal)?;
    let sources = session.sources().map_err(internal)?;

    let refresh_ctx = ctx.clone();
    let refresh: Refresh = Box::new(move || {
        match resolve_outcome(&refresh_ctx).map_err(|error| error.to_string())? {
            StreamingPreviewOutcome::Multitrack(fresh) => Ok(Fresh {
                media: host_media(&refresh_ctx, &fresh),
                specs: fresh.stems,
                size: fresh.container.size_bytes,
            }),
            _ => Err("the source no longer offers this multitrack preview".to_owned()),
        }
    });
    let failure_ctx = ctx.clone();
    let worker = Worker {
        media: host_media(ctx, &resolved),
        size: resolved.container.size_bytes,
        specs: resolved.stems.clone(),
        demuxer,
        session,
        alive: ctx.alive(),
        refresh,
        on_failure: Box::new(move |message| {
            failure_ctx.report_stream_failure(message);
            failure_ctx.cancellation.cancel();
        }),
    };
    std::thread::spawn(move || worker.run());

    let channels = sources
        .into_iter()
        .map(|(spec, source)| {
            (
                PreviewStemChannel::new(spec.id, channel_role(spec.role), spec.label),
                source,
            )
        })
        .collect();
    let stems = dynamic_stems::spawn_dynamic_stem_decoders(channels, ctx.keep_parked())
        .map_err(|error| PlaybackError::AudioDecodeFailed(error.to_string()))?;
    if !ctx.is_active() {
        return Ok(());
    }
    ctx.send(PlaybackCommand::InstallReady {
        request_id: ctx.request.id(),
        song_id: ctx.song_id.clone(),
        ready: Box::new(ReadyTrack::Streaming {
            sample_rate: stems.metadata.sample_rate_hz,
            channels: stems.metadata.channels,
            duration_ms: stems
                .metadata
                .duration_ms
                .or(resolved.container.duration_ms)
                .unwrap_or(0),
            original: stems.track,
            stems: None,
            cdg: None,
            cdg_error: None,
        }),
    })?;
    for handle in stems.decode_handles {
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            if let Ok(Err(error)) = handle.join() {
                if ctx.is_active() {
                    ctx.report_stream_failure(format!(
                        "the preview stem failed to decode: {error}"
                    ));
                    ctx.cancellation.cancel();
                }
            }
        });
    }
    Ok(())
}

fn open_session(
    root: &Path,
    request_id: u64,
    specs: &[PreviewStemSpec],
    alive: Alive,
) -> io::Result<Option<Arc<MuxSession>>> {
    static ORPHAN_SWEEP: std::sync::Once = std::sync::Once::new();
    // Earlier processes can leave session directories behind. Sweeping only
    // before this process creates its first session never touches a live one.
    ORPHAN_SWEEP.call_once(|| remove_orphan_sessions(root));
    if !alive() {
        return Ok(None);
    }
    std::fs::create_dir_all(root)?;
    MuxSession::new(root, request_id, specs, alive).map(Some)
}

fn remove_orphan_sessions(root: &Path) {
    let Ok(entries) = std::fs::read_dir(root) else {
        return;
    };
    for entry in entries.flatten() {
        if entry.file_name().to_string_lossy().starts_with("mux-") {
            let _ = std::fs::remove_dir_all(entry.path());
        }
    }
}

/// Owns the download until the preview stops.
pub(super) struct Worker {
    pub media: PreviewMedia,
    pub size: Option<u64>,
    pub specs: Vec<PreviewStemSpec>,
    pub demuxer: MuxDemuxer,
    pub session: Arc<MuxSession>,
    pub alive: Alive,
    pub refresh: Refresh,
    pub on_failure: Box<dyn Fn(String) + Send>,
}

impl Worker {
    /// A finished download keeps the session until the preview stops:
    /// decoders still seek in the stem files.
    pub(super) fn run(self) {
        let Self {
            media,
            size,
            specs,
            demuxer,
            session,
            alive,
            refresh,
            on_failure,
        } = self;
        let mut fetch = Fetch {
            media,
            size,
            specs,
            demuxer,
            alive: Arc::clone(&alive),
            refresh,
            received: 0,
            failures: 0,
            refreshed: false,
        };
        match fetch.run() {
            Ok(()) => {
                while alive() {
                    std::thread::sleep(STEP);
                }
            }
            Err(message) => {
                let wanted = alive();
                session.cleanup();
                if wanted {
                    on_failure(message);
                }
            }
        }
        session.cleanup();
    }
}

enum Attempt {
    Done,
    Expired,
    Retry(String),
    Fatal(String),
}

struct Fetch {
    media: PreviewMedia,
    size: Option<u64>,
    specs: Vec<PreviewStemSpec>,
    demuxer: MuxDemuxer,
    alive: Alive,
    refresh: Refresh,
    /// Container bytes already given to the demuxer.
    received: u64,
    failures: u32,
    refreshed: bool,
}

impl Fetch {
    fn run(&mut self) -> Result<(), String> {
        loop {
            if !(self.alive)() {
                return Err("preview stopped".to_owned());
            }
            let before = self.received;
            match self.attempt() {
                Attempt::Done => return Ok(()),
                Attempt::Fatal(message) => return Err(message),
                Attempt::Expired => self.refresh_link()?,
                Attempt::Retry(message) => {
                    self.failures = if self.received - before >= MIN_RETRY_PROGRESS_BYTES {
                        1
                    } else {
                        self.failures + 1
                    };
                    if self.failures >= MAX_FAILURES {
                        return Err(format!("the preview could not be downloaded: {message}"));
                    }
                    self.pause(Duration::from_millis(200 * u64::from(self.failures)))?;
                }
            }
        }
    }

    fn pause(&self, total: Duration) -> Result<(), String> {
        let mut slept = Duration::ZERO;
        while slept < total {
            if !(self.alive)() {
                return Err("preview stopped".to_owned());
            }
            std::thread::sleep(STEP);
            slept += STEP;
        }
        Ok(())
    }

    fn refresh_link(&mut self) -> Result<(), String> {
        if self.refreshed {
            return Err("the preview stream failed again after refreshing its link".to_owned());
        }
        self.refreshed = true;
        let fresh = (self.refresh)()
            .map_err(|error| format!("could not refresh the preview link: {error}"))?;
        let same_stems = fresh.specs.len() == self.specs.len()
            && fresh.specs.iter().zip(&self.specs).all(|(a, b)| {
                a.id == b.id
                    && a.entry_id == b.entry_id
                    && a.role == b.role
                    && a.size_bytes == b.size_bytes
                    && a.file_extension == b.file_extension
            });
        let same_size = match (fresh.size, self.size) {
            (Some(a), Some(b)) => a == b,
            (Some(a), None) => a >= self.received,
            _ => true,
        };
        if !same_stems || !same_size {
            return Err("the refreshed preview no longer matches the one playing".to_owned());
        }
        self.media = fresh.media;
        self.size = fresh.size.or(self.size);
        Ok(())
    }

    fn attempt(&mut self) -> Attempt {
        let mut response = match self.media.open(self.received, None, &self.alive) {
            Ok(response) => response,
            Err(error) if error.expired => return Attempt::Expired,
            Err(error) => return Attempt::Retry(error.message),
        };
        match response.status() {
            206 => {
                if let Err(message) = self.check_range(response.content_range()) {
                    return Attempt::Fatal(message);
                }
            }
            200 if self.received == 0 => {
                if let Some(length) = response.content_length() {
                    if self.size.is_some_and(|size| size != length) {
                        return Attempt::Fatal("the preview size changed".to_owned());
                    }
                    self.size = Some(length);
                }
            }
            200 | 416 => {
                return Attempt::Fatal(
                    "the audio host does not support ranged streaming".to_owned(),
                )
            }
            403 | 410 => return Attempt::Expired,
            status => return Attempt::Retry(format!("unexpected status {status}")),
        }
        if self.size.is_none() {
            self.size = response
                .content_length()
                .map(|length| self.received + length);
        }
        loop {
            match response.chunk(&self.alive) {
                Ok(Some(bytes)) => {
                    let remaining = self
                        .size
                        .map_or(u64::MAX, |size| size.saturating_sub(self.received));
                    if bytes.len() as u64 > remaining {
                        return Attempt::Fatal("the preview is longer than announced".to_owned());
                    }
                    if let Err(error) = self.demuxer.push(&bytes) {
                        return Attempt::Fatal(error.to_string());
                    }
                    self.received += bytes.len() as u64;
                    if self.size == Some(self.received) {
                        return self.finish();
                    }
                }
                Ok(None) if self.size.is_none() => {
                    self.size = Some(self.received);
                    return self.finish();
                }
                Ok(None) => return Attempt::Retry("the connection ended early".to_owned()),
                Err(message) => return Attempt::Retry(message),
            }
        }
    }

    fn finish(&mut self) -> Attempt {
        match self.demuxer.finish() {
            Ok(()) => Attempt::Done,
            Err(error) => Attempt::Fatal(error.to_string()),
        }
    }

    /// A resumed body must start exactly where the parser stopped and
    /// describe the same container.
    fn check_range(&mut self, header: Option<&str>) -> Result<(), String> {
        let header = header.ok_or("the audio host sent no Content-Range")?;
        let (range, total) = header
            .trim()
            .strip_prefix("bytes ")
            .and_then(|value| value.split_once('/'))
            .ok_or("the audio host sent an invalid Content-Range")?;
        let start: u64 = range
            .split('-')
            .next()
            .and_then(|start| start.trim().parse().ok())
            .ok_or("the audio host sent an invalid Content-Range")?;
        if start != self.received {
            return Err("the audio host resumed at the wrong offset".to_owned());
        }
        if let Ok(total) = total.trim().parse::<u64>() {
            if self.size.is_some_and(|size| size != total) {
                return Err("the preview size changed".to_owned());
            }
            self.size = Some(total);
        }
        Ok(())
    }
}
