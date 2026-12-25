//! The paste probe: asks a second clipboard handle what it offers, on a worker thread where the clipboard allows it.

use craft_host::Wake;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, TryRecvError};
use std::time::{Duration, Instant};

use super::backend::ClipboardBackend;

/// How often the probe's worker looks at the clipboard while the UI wants to know: 250 ms.
pub const PROBE_INTERVAL: Duration = Duration::from_millis(250);
/// How long dropping the probe waits for the worker to let go of its handle: 27 s, an unanswered X11 read's limit
/// plus the worker's own stop, so on X11 the app's handle is the last one dropped and hands the copy to the clipboard
/// manager. The wait ends as soon as the worker drops its handle.
pub const PROBE_STOP_WAIT: Duration = Duration::from_secs(27);
/// How often a window with nothing else to do is woken to look for itself, for a clipboard only the caller may ask.
/// Slower than [`PROBE_INTERVAL`]: each wake draws a frame.
const WAKE_INTERVAL: Duration = Duration::from_secs(1);

/// Whether Paste has something to take from the system clipboard.
///
/// Usually asked on a worker thread. `has()` can block for seconds when the clipboard owner never
/// answers (an unresponsive X11 client), so it then never runs on the thread that draws the window:
/// the worker owns a second clipboard handle, looks every [`PROBE_INTERVAL`] while wanted (not at
/// all otherwise), sends its verdict when it changes and calls [`Wake::wake`], so the app runs a
/// frame that reads it with [`pasteable`](Self::pasteable). Dropping the probe stops the worker and
/// waits up to [`PROBE_STOP_WAIT`] for it to drop its handle (on X11 the last handle hands the copy
/// to the clipboard manager before exit).
///
/// On macOS a clipboard with a [`ClipboardBackend::caller_thread_stamp`] is instead asked only
/// inside [`pasteable`](Self::pasteable), on the caller's thread, and only when the stamp moved. The
/// worker then never touches the clipboard: it wakes the app once a second while wanted, so a copy
/// made in another app is seen by an idle window too.
pub struct ClipboardProbe {
    wants: Option<Sender<bool>>,
    wanted: bool,
    look: Look,
    last: bool,
}

/// Who looks at the clipboard.
enum Look {
    /// The worker, which sends what it found.
    Worker(Receiver<bool>),
    /// The thread calling `pasteable`.
    Caller { backend: Box<dyn ClipboardBackend>, mimes: Vec<&'static str>, stamp: Option<u64> },
}

impl ClipboardProbe {
    /// Starts the probe with the backend `make` builds (on the worker; on macOS on the calling thread, which must be
    /// the one that draws), asking for `mimes`. `None` on wasm or when the thread can't be spawned: the app asks
    /// [`Clipboard::has`](crate::clipboard::Clipboard::has) in line instead.
    // vectorcraft: crates/ui-egui/src/clipboard_probe.rs:33 Probe::start
    pub fn start(make: Box<dyn FnOnce() -> Box<dyn ClipboardBackend> + Send>, mimes: Vec<&'static str>, wake: Wake) -> Option<Self> {
        if cfg!(target_arch = "wasm32") {
            return None;
        }
        // Only macOS has such a clipboard; elsewhere the backend is built on the worker.
        let make = if cfg!(target_os = "macos") {
            let mut backend = make();
            if backend.caller_thread_stamp().is_some() {
                return Self::on_caller(backend, mimes, wake);
            }
            Box::new(move || backend)
        } else {
            make
        };
        let (wants, wanted_rx) = std::sync::mpsc::channel();
        let (verdict_tx, verdicts) = std::sync::mpsc::channel();
        std::thread::Builder::new()
            .name("craft-clipboard-probe".into())
            .spawn(move || {
                let mut backend = make();
                let (mut wanted, mut sent) = (false, None);
                loop {
                    if wanted {
                        // This thread may wait here for a slow owner; the UI's never does.
                        let verdict = backend.has_in_background(&mimes);
                        if sent != Some(verdict) {
                            if verdict_tx.send(verdict).is_err() {
                                break;
                            }
                            sent = Some(verdict);
                            wake.wake();
                        }
                    }
                    // Sleep until the next look (none while unwanted) or the UI's next word.
                    let next =
                        if wanted { wanted_rx.recv_timeout(PROBE_INTERVAL) } else { wanted_rx.recv().map_err(|_| RecvTimeoutError::Disconnected) };
                    match next {
                        Ok(w) => wanted = w,
                        Err(RecvTimeoutError::Timeout) => {}
                        Err(RecvTimeoutError::Disconnected) => break,
                    }
                }
                // The handle goes before the probe's drop stops waiting: on X11 the last handle
                // alive hands the app's copy to the clipboard manager, which must finish first.
                drop(backend);
                drop(verdict_tx);
            })
            .ok()?;
        Some(Self { wants: Some(wants), wanted: false, look: Look::Worker(verdicts), last: false })
    }

    /// A probe that looks on the caller's thread; its worker only wakes the app while wanted.
    fn on_caller(backend: Box<dyn ClipboardBackend>, mimes: Vec<&'static str>, wake: Wake) -> Option<Self> {
        let (wants, wanted_rx) = std::sync::mpsc::channel();
        std::thread::Builder::new()
            .name("craft-clipboard-probe".into())
            .spawn(move || {
                let mut wanted = false;
                loop {
                    let next =
                        if wanted { wanted_rx.recv_timeout(WAKE_INTERVAL) } else { wanted_rx.recv().map_err(|_| RecvTimeoutError::Disconnected) };
                    match next {
                        Ok(w) => wanted = w,
                        Err(RecvTimeoutError::Timeout) => wake.wake(),
                        Err(RecvTimeoutError::Disconnected) => break,
                    }
                }
            })
            .ok()?;
        Some(Self { wants: Some(wants), wanted: false, look: Look::Caller { backend, mimes, stamp: None }, last: false })
    }

    /// Paste can take from the system clipboard: `wanted` (nothing copied in the app, a document
    /// open) and the latest look says so. Never waits for the worker. `None` once the worker is
    /// gone.
    // vectorcraft: crates/ui-egui/src/clipboard_probe.rs:76 Probe::pasteable
    pub fn pasteable(&mut self, wanted: bool) -> Option<bool> {
        if wanted != self.wanted {
            self.wants.as_ref()?.send(wanted).ok()?;
            self.wanted = wanted;
        }
        match &mut self.look {
            Look::Worker(verdicts) => loop {
                match verdicts.try_recv() {
                    Ok(verdict) => self.last = verdict,
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => return None,
                }
            },
            Look::Caller { backend, mimes, stamp } => {
                if wanted {
                    let now = backend.caller_thread_stamp();
                    if now != *stamp {
                        self.last = backend.has_in_background(mimes);
                        *stamp = now;
                    }
                }
            }
        }
        Some(wanted && self.last)
    }
}

impl Drop for ClipboardProbe {
    // vectorcraft: crates/ui-egui/src/clipboard_probe.rs:94 Probe::drop
    fn drop(&mut self) {
        self.wants = None;
        // A caller's handle drops with the probe.
        let Look::Worker(verdicts) = &self.look else { return };
        let end = Instant::now() + PROBE_STOP_WAIT;
        while verdicts.recv_timeout(end.saturating_duration_since(Instant::now())).is_ok() {}
    }
}
