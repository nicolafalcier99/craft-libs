//! The exports that run now, and how to end them all: what a host asks before it quits.

use std::sync::atomic::Ordering;
use std::time::Duration;

use super::{QueueStatus, file_name};
use crate::{Job, JobKind, Session};

/// The export a quit would stop.
#[derive(Clone, Debug, PartialEq)]
pub struct RunningExport {
    pub name: String,
    /// The share of it done, 0 to 1.
    pub share: f32,
}

fn running(job: &Job) -> bool {
    matches!(job.kind, JobKind::Export | JobKind::QuickExport | JobKind::Queue) && job.result.lock().unwrap_or_else(|e| e.into_inner()).is_none()
}

/// The first export that runs, or the queue's next item where the queue is between two. `None` when nothing is being
/// exported.
pub fn exports_running(s: &Session) -> Option<RunningExport> {
    if let Some(job) = s.jobs.iter().find(|job| running(job)) {
        // a queue's job is labelled with its sequence too: the file is what is asked about
        let queued = s.export_queue.items.iter().find(|item| item.job == Some(job.id));
        let name = queued.map_or_else(|| job.label.clone(), |item| file_name(&item.settings.path));
        return Some(RunningExport { name, share: job.progress.fraction() });
    }
    let waiting = s.export_queue.items.iter().find(|item| s.export_queue.running && item.status == QueueStatus::Ready)?;
    Some(RunningExport { name: file_name(&waiting.settings.path), share: 0.0 })
}

/// Stop the queue, cancel every export that runs and wait up to `max` for them to end, so that each can take its
/// unfinished file away. Whether all of them ended.
pub fn stop_exports_and_wait(s: &mut Session, max: Duration) -> bool {
    s.export_queue.running = false;
    for job in s.jobs.iter().filter(|job| running(job)) {
        job.progress.cancel.store(true, Ordering::Relaxed);
    }
    let started = web_time::Instant::now();
    loop {
        // ends a stepped export and settles the queue's items
        s.pump_jobs(Duration::ZERO);
        if exports_running(s).is_none() {
            return true;
        }
        if started.elapsed() >= max {
            return false;
        }
        // a browser has neither threads to wait for nor a sleep
        if !cfg!(target_arch = "wasm32") {
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}
