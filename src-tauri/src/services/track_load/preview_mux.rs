//! Incremental `kit_mux_v1` demuxer feeding growable stem sources.
//!
//! One sequential download is split into per-stem temporary files while
//! decoders read the contiguous prefix that has arrived. Chunks of an entry
//! must arrive at sequential offsets, so the readable frontier of a stem is
//! always its written byte count. Entries no stem spec declares are
//! validated and discarded.

use super::preview_stream::Alive;
use crate::catalog::PreviewStemSpec;
use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError},
    time::Duration,
};
use symphonia::core::io::MediaSource;

/// The fourth header byte is the directory entry count.
const MAGIC: [u8; 3] = [0x01, 0xCE, 0xD7];
const HEADER: usize = MAGIC.len() + 1;
const DIRECTORY_ENTRY: usize = 5;
const CHUNK_HEADER: usize = 9;
/// Longest a blocked reader sleeps before re-checking cancellation.
const CANCEL_POLL: Duration = Duration::from_millis(25);

struct Shared {
    written: Vec<u64>,
    error: Option<String>,
    finished: bool,
    cleaned: bool,
}

/// Ephemeral directory of stem files shared by the demuxer and all readers.
pub(super) struct MuxSession {
    dir: PathBuf,
    specs: Vec<PreviewStemSpec>,
    alive: Alive,
    shared: Mutex<Shared>,
    wake: Condvar,
}

impl MuxSession {
    pub(super) fn new(
        root: &Path,
        session_id: u64,
        specs: &[PreviewStemSpec],
        alive: Alive,
    ) -> io::Result<Arc<Self>> {
        if specs.is_empty()
            || specs
                .iter()
                .enumerate()
                .any(|(i, s)| specs[..i].iter().any(|o| o.entry_id == s.entry_id))
        {
            return Err(invalid("stem specs must be nonempty with unique entry ids"));
        }
        let dir = root.join(format!("mux-{session_id}"));
        match fs::remove_dir_all(&dir) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
            _ => {}
        }
        fs::create_dir_all(&dir)?;
        let session = Arc::new(Self {
            dir,
            specs: specs.to_vec(),
            alive,
            shared: Mutex::new(Shared {
                written: vec![0; specs.len()],
                error: None,
                finished: false,
                cleaned: false,
            }),
            wake: Condvar::new(),
        });
        for index in 0..specs.len() {
            File::create(session.stem_path(index))?;
        }
        Ok(session)
    }

    /// One independent seekable source per declared stem.
    pub(super) fn sources(
        self: &Arc<Self>,
    ) -> io::Result<Vec<(PreviewStemSpec, Box<dyn MediaSource>)>> {
        self.specs
            .iter()
            .enumerate()
            .map(|(index, spec)| {
                let source = GrowableStemSource {
                    session: Arc::clone(self),
                    index,
                    file: File::open(self.stem_path(index))?,
                    pos: 0,
                    total: spec.size_bytes,
                };
                Ok((spec.clone(), Box::new(source) as Box<dyn MediaSource>))
            })
            .collect()
    }

    /// Remove the session directory and release blocked readers.
    pub(super) fn cleanup(&self) {
        {
            let mut shared = self.lock();
            if shared.cleaned {
                return;
            }
            shared.cleaned = true;
        }
        self.wake.notify_all();
        let _ = fs::remove_dir_all(&self.dir);
    }

    fn stem_path(&self, index: usize) -> PathBuf {
        self.dir.join(format!("stem-{index}"))
    }

    fn lock(&self) -> MutexGuard<'_, Shared> {
        self.shared.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn advance(&self, index: usize, bytes: u64) {
        self.lock().written[index] += bytes;
        self.wake.notify_all();
    }

    fn fail(&self, message: &str) {
        self.lock().error.get_or_insert_with(|| message.to_owned());
        self.wake.notify_all();
    }

    fn finish(&self) {
        self.lock().finished = true;
        self.wake.notify_all();
    }
}

impl Drop for MuxSession {
    fn drop(&mut self) {
        self.cleanup();
    }
}

fn invalid(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.into())
}

/// Reads the bytes of one stem that have arrived and blocks at the frontier.
/// Dropping one source never stops the download: a format probe drops its
/// source while the decoder still needs the others.
struct GrowableStemSource {
    session: Arc<MuxSession>,
    index: usize,
    file: File,
    pos: u64,
    total: u64,
}

impl GrowableStemSource {
    /// Block until bytes past `pos` exist; returns the written frontier.
    fn wait_for_data(&self) -> io::Result<Option<u64>> {
        let session = &self.session;
        let mut shared = session.lock();
        loop {
            if shared.cleaned || !(session.alive)() {
                return Err(io::Error::new(
                    io::ErrorKind::ConnectionAborted,
                    "preview stopped",
                ));
            }
            if self.pos >= self.total {
                return Ok(None);
            }
            let written = shared.written[self.index];
            if written > self.pos {
                return Ok(Some(written));
            }
            if let Some(message) = &shared.error {
                return Err(io::Error::other(message.clone()));
            }
            if shared.finished {
                return Err(io::ErrorKind::UnexpectedEof.into());
            }
            shared = session
                .wake
                .wait_timeout(shared, CANCEL_POLL)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
    }
}

impl Read for GrowableStemSource {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        let Some(written) = self.wait_for_data()? else {
            return Ok(0);
        };
        let len = buf
            .len()
            .min(usize::try_from(written - self.pos).unwrap_or(usize::MAX));
        self.file.seek(SeekFrom::Start(self.pos))?;
        let read = self.file.read(&mut buf[..len])?;
        self.pos += read as u64;
        Ok(read)
    }
}

impl Seek for GrowableStemSource {
    fn seek(&mut self, from: SeekFrom) -> io::Result<u64> {
        let target = match from {
            SeekFrom::Start(offset) => Some(offset),
            SeekFrom::Current(delta) => self.pos.checked_add_signed(delta),
            SeekFrom::End(delta) => self.total.checked_add_signed(delta),
        };
        self.pos = target.ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidInput, "seek before start of stem")
        })?;
        Ok(self.pos)
    }
}

impl MediaSource for GrowableStemSource {
    fn is_seekable(&self) -> bool {
        true
    }

    fn byte_len(&self) -> Option<u64> {
        // Ogg probes the tail when length is known, even on a growable source.
        let spec = &self.session.specs[self.index];
        if spec.file_extension.eq_ignore_ascii_case("ogg")
            && self.session.lock().written[self.index] < self.total
        {
            None
        } else {
            Some(self.total)
        }
    }
}

struct Entry {
    id: u8,
    total: u64,
    written: u64,
    stem: Option<usize>,
}

#[derive(Clone, Copy)]
enum Phase {
    Magic,
    Directory,
    Header,
    Payload { entry: usize, remaining: u64 },
}

/// Parses pushed container bytes of any slice size into stem files.
pub(super) struct MuxDemuxer {
    session: Arc<MuxSession>,
    writers: Vec<File>,
    phase: Phase,
    buf: Vec<u8>,
    entries: Vec<Entry>,
    directory_len: usize,
    failed: Option<String>,
}

impl MuxDemuxer {
    pub(super) fn new(session: Arc<MuxSession>) -> io::Result<Self> {
        let writers = (0..session.specs.len())
            .map(|index| {
                OpenOptions::new()
                    .append(true)
                    .open(session.stem_path(index))
            })
            .collect::<io::Result<_>>()?;
        Ok(Self {
            session,
            writers,
            phase: Phase::Magic,
            buf: Vec::new(),
            entries: Vec::new(),
            directory_len: 0,
            failed: None,
        })
    }

    pub(super) fn push(&mut self, data: &[u8]) -> io::Result<()> {
        self.guarded(|this| this.consume(data))
    }

    /// Declare the end of the container; every stem must be complete.
    pub(super) fn finish(&mut self) -> io::Result<()> {
        self.guarded(|this| {
            if !matches!(this.phase, Phase::Header) || !this.buf.is_empty() {
                return Err("truncated container".into());
            }
            let complete = {
                let shared = this.session.lock();
                this.session
                    .specs
                    .iter()
                    .zip(&shared.written)
                    .all(|(spec, written)| *written == spec.size_bytes)
            };
            if !complete {
                return Err("truncated container: stem incomplete".into());
            }
            this.session.finish();
            Ok(())
        })
    }

    fn guarded(&mut self, step: impl FnOnce(&mut Self) -> Result<(), String>) -> io::Result<()> {
        if let Some(message) = &self.failed {
            return Err(invalid(message.clone()));
        }
        step(self).map_err(|message| {
            self.session.fail(&message);
            self.failed = Some(message.clone());
            invalid(message)
        })
    }

    fn fill(&mut self, data: &mut &[u8], wanted: usize) -> bool {
        let take = (wanted - self.buf.len()).min(data.len());
        self.buf.extend_from_slice(&data[..take]);
        *data = &data[take..];
        self.buf.len() == wanted
    }

    fn entry_index(&self, id: u8) -> Option<usize> {
        self.entries.iter().position(|entry| entry.id == id)
    }

    fn consume(&mut self, mut data: &[u8]) -> Result<(), String> {
        loop {
            match self.phase {
                Phase::Magic => {
                    if !self.fill(&mut data, HEADER) {
                        return Ok(());
                    }
                    if self.buf[..MAGIC.len()] != MAGIC || self.buf[MAGIC.len()] == 0 {
                        return Err("invalid kit_mux magic".into());
                    }
                    self.directory_len = usize::from(self.buf[MAGIC.len()]);
                    self.buf.clear();
                    self.phase = Phase::Directory;
                }
                Phase::Directory => {
                    if self.entries.len() == self.directory_len {
                        self.end_directory()?;
                        continue;
                    }
                    if !self.fill(&mut data, DIRECTORY_ENTRY) {
                        return Ok(());
                    }
                    if self.entry_index(self.buf[0]).is_some() {
                        return Err("duplicate directory entry".into());
                    }
                    let total =
                        u32::from_be_bytes([self.buf[1], self.buf[2], self.buf[3], self.buf[4]]);
                    self.entries.push(Entry {
                        id: self.buf[0],
                        total: u64::from(total),
                        written: 0,
                        stem: None,
                    });
                    self.buf.clear();
                }
                Phase::Header => {
                    if !self.fill(&mut data, CHUNK_HEADER) {
                        return Ok(());
                    }
                    self.begin_chunk()?;
                }
                Phase::Payload { entry, remaining } => {
                    if data.is_empty() {
                        return Ok(());
                    }
                    let take = data
                        .len()
                        .min(usize::try_from(remaining).unwrap_or(usize::MAX));
                    if let Some(stem) = self.entries[entry].stem {
                        self.writers[stem]
                            .write_all(&data[..take])
                            .map_err(|error| format!("stem write failed: {error}"))?;
                        self.session.advance(stem, take as u64);
                    }
                    data = &data[take..];
                    let remaining = remaining - take as u64;
                    self.phase = if remaining == 0 {
                        Phase::Header
                    } else {
                        Phase::Payload { entry, remaining }
                    };
                }
            }
        }
    }

    fn end_directory(&mut self) -> Result<(), String> {
        for (stem, spec) in self.session.specs.iter().enumerate() {
            let index = self
                .entry_index(spec.entry_id)
                .ok_or("directory is missing a declared stem entry")?;
            if self.entries[index].total != spec.size_bytes {
                return Err("directory size disagrees with stem spec".into());
            }
            self.entries[index].stem = Some(stem);
        }
        self.phase = Phase::Header;
        Ok(())
    }

    fn begin_chunk(&mut self) -> Result<(), String> {
        let header = std::mem::take(&mut self.buf);
        let len = u64::from(u32::from_be_bytes([
            header[1], header[2], header[3], header[4],
        ]));
        let offset = u64::from(u32::from_be_bytes([
            header[5], header[6], header[7], header[8],
        ]));
        let entry = self
            .entry_index(header[0])
            .ok_or("chunk for unknown entry")?;
        let state = &mut self.entries[entry];
        if offset != state.written {
            return Err("chunk offset is not sequential".into());
        }
        if offset + len > state.total {
            return Err("chunk exceeds entry bounds".into());
        }
        state.written += len;
        self.phase = if len == 0 {
            Phase::Header
        } else {
            Phase::Payload {
                entry,
                remaining: len,
            }
        };
        Ok(())
    }
}
