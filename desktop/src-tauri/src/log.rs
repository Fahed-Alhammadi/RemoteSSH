//! The message log, batched: lines collect for 50 ms and go to the renderer in one `event:log`, so a
//! chatty server or a long folder delete never floods IPC (Electron's `Controller.log`).

use crate::types::{LogKind, LogLine};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::runtime::Handle;

pub const LOG_DELAY: Duration = Duration::from_millis(50);

type Sink = Arc<dyn Fn(Vec<LogLine>) + Send + Sync>;

#[derive(Default)]
struct Buffer {
    lines: Vec<LogLine>,
    next_id: u64,
    /// A flush is scheduled.
    pending: bool,
}

/// Cheap to clone; clones share one buffer.
#[derive(Clone)]
pub struct LogBatcher {
    buffer: Arc<Mutex<Buffer>>,
    sink: Sink,
    runtime: Handle,
}

impl LogBatcher {
    /// `sink` receives each batch. Needs a Tokio runtime (the current one, else Tauri's).
    pub fn new(sink: impl Fn(Vec<LogLine>) + Send + Sync + 'static) -> Self {
        Self {
            buffer: Arc::default(),
            sink: Arc::new(sink),
            runtime: Handle::try_current()
                .unwrap_or_else(|_| tauri::async_runtime::handle().inner().clone()),
        }
    }

    pub fn log(&self, kind: LogKind, text: impl Into<String>) {
        let mut b = self.buffer.lock().unwrap();
        b.next_id += 1;
        let line = LogLine {
            id: b.next_id,
            time: chrono::Utc::now().timestamp_millis(),
            kind,
            text: text.into(),
        };
        b.lines.push(line);
        if b.pending {
            return;
        }
        b.pending = true;
        drop(b);
        let this = self.clone();
        self.runtime.spawn(async move {
            tokio::time::sleep(LOG_DELAY).await;
            this.flush();
        });
    }

    pub fn status(&self, text: impl Into<String>) {
        self.log(LogKind::Status, text);
    }

    pub fn error(&self, text: impl Into<String>) {
        self.log(LogKind::Error, text);
    }

    /// Sends what is buffered now (also used on quit).
    pub fn flush(&self) {
        let lines = {
            let mut b = self.buffer.lock().unwrap();
            b.pending = false;
            std::mem::take(&mut b.lines)
        };
        if !lines.is_empty() {
            (self.sink)(lines);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn batcher() -> (LogBatcher, Arc<Mutex<Vec<Vec<LogLine>>>>) {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let sink = seen.clone();
        (
            LogBatcher::new(move |lines| sink.lock().unwrap().push(lines)),
            seen,
        )
    }

    #[tokio::test(start_paused = true)]
    async fn sends_one_batch_per_50_ms_window() {
        let (log, seen) = batcher();
        log.status("one");
        log.error("two");
        tokio::time::sleep(Duration::from_millis(49)).await;
        assert!(seen.lock().unwrap().is_empty());
        log.status("three");
        tokio::time::sleep(Duration::from_millis(2)).await;
        {
            let batches = seen.lock().unwrap();
            assert_eq!(batches.len(), 1);
            let texts: Vec<_> = batches[0].iter().map(|l| l.text.as_str()).collect();
            assert_eq!(texts, ["one", "two", "three"]);
            let ids: Vec<_> = batches[0].iter().map(|l| l.id).collect();
            assert_eq!(ids, [1, 2, 3]);
            assert_eq!(batches[0][1].kind, LogKind::Error);
        }
        log.status("four");
        tokio::time::sleep(Duration::from_millis(60)).await;
        let batches = seen.lock().unwrap();
        assert_eq!(batches.len(), 2);
        assert_eq!(batches[1][0].text, "four");
        assert_eq!(batches[1][0].id, 4);
    }

    #[tokio::test(start_paused = true)]
    async fn nothing_is_sent_without_lines() {
        let (log, seen) = batcher();
        log.flush();
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert!(seen.lock().unwrap().is_empty());
    }
}
