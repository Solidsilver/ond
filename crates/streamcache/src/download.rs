//! One file being fetched: shared state plus the async task that fills it.

use crate::disk::PartFile;
use crate::fetch::{self, FetchError, ReplyCheck, redact};
use crate::ranges::RangeSet;
use std::fs::{File, OpenOptions};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};
use tokio::sync::Notify;

/// A reader asking for bytes this close ahead of the download cursor waits for
/// them instead of starting a new request.
const LOOKAHEAD: u64 = 512 * 1024;
/// Consecutive failed requests before the download gives up. A response that
/// breaks or ends without adding new bytes counts as a failure too. Otherwise
/// a server that keeps sending the same short body would retry forever. A
/// server that can't be reached once the download has begun is given
/// `Download::outage` instead: nothing is wrong with the file.
const MAX_FAILURES: u32 = 4;

#[derive(Debug, Default)]
pub(crate) struct DlState {
    /// Total size, once the server has told us (or the stream ended).
    pub len: Option<u64>,
    /// Set once the first response arrived, so `len` is as known as it will get.
    pub headers: bool,
    pub ranges: RangeSet,
    /// Offset a blocked reader is waiting on.
    pub wanted: Option<u64>,
    /// Where the active request is writing.
    pub cursor: u64,
    pub error: Option<String>,
    pub complete: bool,
}

pub(crate) struct Download {
    pub name: String,
    pub part_path: PathBuf,
    pub final_path: PathBuf,
    state: Mutex<DlState>,
    /// Readers wait on this for new bytes, errors and completion.
    pub cond: Condvar,
    /// Wakes the task for a relocation request or cancellation.
    pub wake: Notify,
    cancelled: AtomicBool,
    /// Readers plus the prefetch slot. Only changed under the cache index lock.
    pub holders: AtomicUsize,
    /// The first wait before retrying, from the cache's configuration.
    retry: Duration,
    /// How long to go on trying once begun, from the cache's configuration.
    outage: Duration,
}

impl Download {
    pub fn new(name: String, part_path: PathBuf, final_path: PathBuf, retry: Duration, outage: Duration) -> Self {
        Self {
            name,
            part_path,
            final_path,
            state: Mutex::default(),
            cond: Condvar::new(),
            wake: Notify::new(),
            cancelled: AtomicBool::new(false),
            holders: AtomicUsize::new(0),
            retry,
            outage,
        }
    }

    pub fn lock(&self) -> MutexGuard<'_, DlState> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Release);
        self.wake.notify_one();
        self.cond.notify_all();
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Acquire)
    }

    /// Ends the download for readers: `Ok` marks it complete, `Err` records the failure.
    pub fn finish(&self, result: Result<(), String>) {
        let mut st = self.lock();
        match result {
            Ok(()) => st.complete = true,
            Err(e) => st.error = Some(e),
        }
        drop(st);
        self.cond.notify_all();
    }
}

/// Fetches `url` into `dl.part_path` until every byte is present. Returns the length.
///
/// One request streams at a time. It starts at offset 0; a reader blocked on an
/// offset outside [cursor, cursor + LOOKAHEAD] makes it drop that response and
/// request `bytes=<offset>-` instead. When a response ends, or runs into bytes
/// already on disk, the next request starts at the first gap after the cursor,
/// wrapping to the start. A server that answers `200` instead of `206` is read
/// once, sequentially, with no relocation.
///
/// The length is the server's, until it turns out wrong or missing: a `416`
/// at offset `n` cuts it to `n`, and a response with no length that runs to
/// its end sets it there. Either way the file is only done once every byte
/// below the length is on disk.
///
/// The file is written on the blocking pool (see [`PartFile`]), and a chunk's
/// range is only published to readers once its write has returned.
///
/// A finished file is synced to disk before this returns. The `.part` is
/// preallocated, so if the rename that follows reached the disk before the
/// data did, a power loss could leave a right-sized file of zeros. The next
/// startup scan would index it as complete.
pub(crate) async fn run(dl: &Download, client: &reqwest::Client, check: &ReplyCheck, url: &str) -> Result<u64, String> {
    let mut options = OpenOptions::new();
    options.create(true).write(true).truncate(true);
    let file = PartFile::open(options, dl.part_path.clone()).await.map_err(io)?;
    let len = fill(dl, client, check, url, &file).await?;
    file.sync_all().await.map_err(io)?;
    Ok(len)
}

fn io(e: std::io::Error) -> String {
    format!("cache file: {e}")
}

/// [`run`]'s download loop, writing into `file`.
async fn fill(dl: &Download, client: &reqwest::Client, check: &ReplyCheck, url: &str, file: &PartFile) -> Result<u64, String> {
    let mut ranged: Option<bool> = None;
    let mut sized = false;
    let mut start = 0u64;
    let mut failures = 0u32;
    // When the server stopped answering, and the tries since. `Instant` stops
    // while the system sleeps, so a night asleep isn't an outage.
    let mut unreachable: Option<(Instant, u32)> = None;

    loop {
        if dl.is_cancelled() {
            return Err("cancelled".into());
        }
        if let Some(len) = done_len(&dl.lock()) {
            return Ok(len);
        }

        let sent = tokio::select! {
            r = fetch::get_from(client, check, url, (ranged != Some(false)).then_some(start)) => r,
            _ = cancelled(dl) => return Err("cancelled".into()),
        };
        let mut body = match sent {
            Ok(b) => {
                unreachable = None;
                b
            }
            Err(FetchError::RangeNotSatisfiable) => {
                // Nothing at `start`: the file ends at or before it. A declared
                // length past that (an estimated transcode size, a truncated
                // file) shrinks to it, so the tail isn't asked for again, and
                // whatever is missing is earlier. Each shrink is strictly
                // smaller, so this can't loop.
                let shrunk = {
                    let mut st = dl.lock();
                    (start > 0 && st.len.is_none_or(|l| start < l)).then(|| {
                        st.len = Some(start);
                        st.ranges.first_gap(0, start).map_or(0, |(gap, _)| gap)
                    })
                };
                if let Some(gap) = shrunk {
                    dl.cond.notify_all();
                    file.set_len(start).await.map_err(io)?;
                    sized = true;
                    start = gap;
                    continue;
                }
                failures += 1;
                if failures > MAX_FAILURES {
                    return Err(FetchError::RangeNotSatisfiable.to_string());
                }
                backoff(dl, failures).await;
                start = 0;
                continue;
            }
            Err(e @ FetchError::Network(_)) if dl.lock().headers => {
                let (since, tries) = unreachable.get_or_insert_with(|| (Instant::now(), 0));
                if since.elapsed() >= dl.outage {
                    return Err(e.to_string());
                }
                *tries += 1;
                if *tries == 1 {
                    tracing::info!("{}: {e}; trying again until the server answers", redact(url));
                }
                backoff(dl, *tries).await;
                continue;
            }
            // Some servers report errors (bad auth, failed transcode) as a body
            // with status 200. Where the reply check caught one, it's not audio
            // and must never be cached.
            Err(e) => {
                failures += 1;
                if failures > MAX_FAILURES || !e.retryable() {
                    return Err(e.to_string());
                }
                backoff(dl, failures).await;
                continue;
            }
        };

        let mut pos = body.start;
        if body.ranged {
            ranged = Some(true);
        } else {
            // 200: the whole body from byte 0. Range isn't supported; read it straight through.
            if ranged.is_none() {
                tracing::debug!("{}: server ignored Range, falling back to a sequential download", redact(url));
            }
            ranged = Some(false);
        }
        {
            let mut st = dl.lock();
            st.len = st.len.or(body.total);
        }
        let len = {
            let mut st = dl.lock();
            st.headers = true;
            st.cursor = pos;
            st.len
        };
        dl.cond.notify_all();
        if !sized && let Some(len) = len {
            // Sparse preallocation so later ranged writes land at their offsets.
            file.set_len(len).await.map_err(io)?;
            sized = true;
        }

        // Stream this response until it ends, runs into bytes already on disk,
        // or the next request should start somewhere else.
        let mut fresh = false;
        let stop = loop {
            // Dropping `body.chunk()` when the other branch wins loses nothing:
            // it only polls the body for its next frame, which stays queued.
            let chunk = tokio::select! {
                biased;
                _ = dl.wake.notified() => {
                    if dl.is_cancelled() {
                        return Err("cancelled".into());
                    }
                    match relocation(&mut dl.lock(), pos, ranged == Some(true)) {
                        Some(w) => break Stop::Restart(w),
                        None => continue,
                    }
                }
                c = body.chunk() => c,
            };
            match chunk {
                Ok(Some(bytes)) => {
                    let end = pos + bytes.len() as u64;
                    file.write_at(pos, bytes).await.map_err(io)?;
                    let mut st = dl.lock();
                    let before = st.ranges.total();
                    st.ranges.insert(pos, end);
                    pos = end;
                    st.cursor = pos;
                    // Only new bytes reset the count. A sequential restart
                    // re-reads what is on disk, and a body that falls short
                    // of its length would otherwise reset it on every pass.
                    if st.ranges.total() > before {
                        fresh = true;
                        failures = 0;
                    }
                    let relocate = relocation(&mut st, pos, ranged == Some(true));
                    let ran_into_data = ranged == Some(true) && st.ranges.available_from(pos) > 0 && st.len.is_none_or(|l| pos < l);
                    drop(st);
                    dl.cond.notify_all();
                    if let Some(w) = relocate {
                        break Stop::Restart(w);
                    }
                    if ran_into_data {
                        break Stop::RanIntoData;
                    }
                }
                Ok(None) => break Stop::Ended,
                Err(e) => {
                    failures += 1;
                    if failures > MAX_FAILURES {
                        return Err(e.to_string());
                    }
                    tracing::debug!("{}: {e}; retrying", redact(url));
                    backoff(dl, failures).await;
                    // Ranged: resume where it broke. Sequential: start over (bytes already written stay valid).
                    break Stop::Restart(if ranged == Some(true) { pos } else { 0 });
                }
            }
        };

        start = match stop {
            Stop::Restart(at) => at,
            Stop::Ended | Stop::RanIntoData => {
                let (gap, learned) = {
                    let mut st = dl.lock();
                    let learned = matches!(stop, Stop::Ended) && st.len.is_none();
                    if learned {
                        // No length given, and a request for everything from here
                        // on ran out: the file ends here. Bytes skipped by an
                        // earlier relocation may still be missing below.
                        st.len = Some(pos);
                    }
                    let gap = match st.len {
                        Some(len) => match st.ranges.first_gap(pos, len).or_else(|| st.ranges.first_gap(0, len)) {
                            Some((gap, _)) => gap,
                            None => return Ok(len),
                        },
                        // Ran into bytes from a relocated request with the end
                        // still unknown: carry on after them.
                        None => pos + st.ranges.available_from(pos),
                    };
                    (gap, learned)
                };
                if learned {
                    dl.cond.notify_all();
                }
                if !fresh {
                    // A whole response added nothing, and the file still has
                    // a gap below its length.
                    failures += 1;
                    if failures > MAX_FAILURES {
                        return Err("the server keeps sending less than the file's length".into());
                    }
                    backoff(dl, failures).await;
                }
                if ranged == Some(true) { gap } else { 0 }
            }
        };
    }
}

/// Why the download stopped reading a response.
enum Stop {
    /// Start the next request here: a reader is waiting elsewhere, or the
    /// response broke.
    Restart(u64),
    /// The body ended.
    Ended,
    /// The response reached bytes already on disk.
    RanIntoData,
}

fn done_len(st: &DlState) -> Option<u64> {
    st.len.filter(|&l| st.ranges.covers(l))
}

/// Where to restart for a blocked reader, if its offset is outside the current stream's reach.
fn relocation(st: &mut DlState, pos: u64, ranged: bool) -> Option<u64> {
    let w = st.wanted?;
    if st.ranges.available_from(w) > 0 {
        st.wanted = None;
        return None;
    }
    if !ranged || (w >= pos && w - pos <= LOOKAHEAD) {
        return None;
    }
    st.wanted = None;
    Some(w)
}

/// Resolves once the download is cancelled.
///
/// This shares `wake` with relocation requests, so while it runs (during a
/// request's connect or a backoff) it can take the wake-up a reader sent. That
/// loses nothing: the reader's offset stays in `wanted`, and the next response
/// checks it after its first chunk, which `get_from` already holds when it
/// returns. So a stalled response doesn't keep a reader waiting elsewhere.
async fn cancelled(dl: &Download) {
    while !dl.is_cancelled() {
        dl.wake.notified().await;
    }
}

async fn backoff(dl: &Download, failures: u32) {
    tokio::select! {
        _ = tokio::time::sleep(fetch::backoff(failures, dl.retry, Duration::from_secs(2))) => {}
        _ = cancelled(dl) => {}
    }
}

/// Opens a read handle on a download that may be renamed to its final path at any moment.
pub(crate) fn open_read(dl: &Download) -> std::io::Result<File> {
    File::open(&dl.part_path).or_else(|_| File::open(&dl.final_path))
}
