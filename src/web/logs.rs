//! a job's log as a browser follows it: lines as they are read, each
//! message's id the number of the line after them, which a browser sends back
//! to resume, on this host or any other

use std::{sync::Arc, time::Duration};

use axum::body::{Body, Bytes};
use tokio::{
    sync::mpsc,
    time::{Instant, sleep, sleep_until, timeout},
};

use super::{
    jobs::{Reading, Stage},
    stream::{HEARTBEAT, Kind, TICK, UNWRITABLE, message},
    view::LogEvent,
};

/// a report leaves at most this often: it is whole every time
const REPORT: Duration = Duration::from_millis(500);
/// lines one message holds at most
const LINES: usize = 4096;

/// the log `reading` reads from line `from` on, until the job ends. it stops
/// without an `ended` if the machine is lost, and the browser asks again
pub fn follow(reading: Arc<Reading>, from: u64) -> Body {
    // one frame in flight: a browser that stops reading holds up its own
    // writer, never a queue
    let (frames, receiver) = mpsc::channel::<Bytes>(1);
    tokio::spawn(write(reading, from, frames));

    Body::from_stream(futures_util::stream::unfold(
        receiver,
        |mut receiver| async move {
            let frame = receiver.recv().await?;
            Some((Ok::<_, std::convert::Infallible>(frame), receiver))
        },
    ))
}

async fn write(reading: Arc<Reading>, from: u64, frames: mpsc::Sender<Bytes>) {
    let mut stage = reading.watch();
    let mut next = from;
    let mut reported: Option<(u64, Instant)> = None;
    loop {
        let (ended, lost) = match &*stage.borrow_and_update() {
            Stage::Ended => (true, false),
            Stage::Lost(_) => (false, true),
            Stage::Behind | Stage::Live => (false, false),
        };
        let news = reading.since(next, LINES);
        next = news.next;

        let mut frame = String::new();
        if !news.lines.is_empty() {
            let lines = news.lines;
            frame += &message(next, &LogEvent::Lines { lines, next });
        }
        let changed = reported.is_none_or(|(revision, _)| revision != news.revision);
        let held = reported
            .map(|(_, at)| at + REPORT)
            .filter(|due| *due > Instant::now() && !ended);
        if !news.more
            && changed
            && held.is_none()
            && let Some(report) = reading.report()
        {
            let report = Box::new(report);
            frame += &message(next, &LogEvent::Report { report });
            reported = Some((news.revision, Instant::now()));
        }
        let over = ended && !news.more;
        if over {
            frame += &message(next, &LogEvent::Ended);
        }
        if !frame.is_empty() {
            let sent = timeout(UNWRITABLE, frames.send(Bytes::from(frame))).await;
            if !matches!(sent, Ok(Ok(()))) {
                return;
            }
        }
        if over || lost && !news.more {
            return;
        }
        if news.more {
            continue;
        }

        // what comes within a tick leaves in one write
        let wrote = Instant::now();
        let due = held.filter(|_| changed);
        loop {
            tokio::select! {
                changed = stage.changed() => {
                    if changed.is_err() {
                        return;
                    }
                    break;
                }
                () = sleep_until(due.unwrap_or(wrote)), if due.is_some() => break,
                () = sleep(HEARTBEAT) => {
                    let beat = frames.send(Bytes::from_static(b":\n\n"));
                    if !matches!(timeout(UNWRITABLE, beat).await, Ok(Ok(()))) {
                        return;
                    }
                }
            }
        }
        sleep_until(wrote + TICK).await;
    }
}

impl Kind for LogEvent {
    fn kind(&self) -> &'static str {
        match self {
            Self::Lines { .. } => "lines",
            Self::Report { .. } => "report",
            Self::Ended => "ended",
            Self::Expired => "expired",
        }
    }
}
