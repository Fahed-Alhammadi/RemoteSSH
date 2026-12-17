//! Persists unfinished transfers so the queue survives a restart.

use super::json_file;
use crate::types::{TransferItem, TransferStatus};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// A background save waits this long, so a busy queue is written about every 2 s, not on every change.
pub const SAVE_DELAY: Duration = Duration::from_secs(2);

pub struct QueueStore {
    inner: Arc<Inner>,
}

struct Inner {
    file: PathBuf,
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    /// The newest rows not written yet.
    pending: Option<Vec<TransferItem>>,
    timer_armed: bool,
    /// Set by `save_now`; a background save still waiting must not replace it.
    finished: bool,
}

fn rows(items: &[TransferItem]) -> Vec<TransferItem> {
    items
        .iter()
        .filter(|i| i.status != TransferStatus::Finished)
        .map(|i| TransferItem {
            speed: None,
            ..i.clone()
        })
        .collect()
}

impl Inner {
    fn write(&self, rows: &[TransferItem]) {
        // A failed save must not break the transfer; the next one tries again.
        let _ = json_file::write_compact(&self.file, &rows);
    }
}

impl QueueStore {
    pub fn open(dir: &std::path::Path) -> Self {
        Self {
            inner: Arc::new(Inner {
                file: dir.join("queue.json"),
                state: Mutex::default(),
            }),
        }
    }

    /// Unfinished transfers; one that was running when the app closed is queued again.
    pub fn load(&self) -> Vec<TransferItem> {
        let raw: Vec<serde_json::Value> = json_file::read(&self.inner.file, Vec::new());
        raw.into_iter()
            .filter_map(|v| serde_json::from_value::<TransferItem>(v).ok())
            .map(|mut i| {
                if i.status == TransferStatus::Transferring {
                    i.status = TransferStatus::Queued;
                    i.speed = None;
                }
                i
            })
            .collect()
    }

    /// Background save while the queue runs: the newest `items` are written at most `SAVE_DELAY` later.
    /// Needs a Tokio runtime for the timer; without one it writes at once.
    pub fn schedule_save(&self, items: &[TransferItem]) {
        let mut state = self.inner.state.lock().unwrap();
        if state.finished {
            return;
        }
        state.pending = Some(rows(items));
        if state.timer_armed {
            return;
        }
        let Ok(handle) = tokio::runtime::Handle::try_current() else {
            if let Some(rows) = state.pending.take() {
                self.inner.write(&rows);
            }
            return;
        };
        state.timer_armed = true;
        let inner = Arc::clone(&self.inner);
        handle.spawn(async move {
            tokio::time::sleep(SAVE_DELAY).await;
            let mut state = inner.state.lock().unwrap();
            state.timer_armed = false;
            if state.finished {
                return;
            }
            if let Some(rows) = state.pending.take() {
                inner.write(&rows);
            }
        });
    }

    /// Writes `items` now, for a caller that runs its own debounce (the transfer manager). Does nothing
    /// after `save_now`, so the final save on quit wins.
    pub fn save(&self, items: &[TransferItem]) {
        let state = self.inner.state.lock().unwrap();
        if state.finished {
            return;
        }
        self.inner.write(&rows(items));
    }

    /// Final synchronous save (on quit); later and pending background saves are dropped.
    pub fn save_now(&self, items: &[TransferItem]) {
        let mut state = self.inner.state.lock().unwrap();
        state.finished = true;
        state.pending = None;
        self.inner.write(&rows(items));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::TransferDirection;

    fn item(id: &str, status: TransferStatus) -> TransferItem {
        TransferItem {
            id: id.into(),
            site_id: "s".into(),
            direction: TransferDirection::Upload,
            local_path: "/a".into(),
            remote_path: "/a".into(),
            size: Some(1),
            status,
            transferred: 0,
            error: None,
            finished_at: None,
            speed: Some(5),
        }
    }

    #[test]
    fn restores_interrupted_transfers_as_queued_and_drops_finished_ones() {
        let dir = tempfile::tempdir().unwrap();
        let q = QueueStore::open(dir.path());
        q.save_now(&[
            item("1", TransferStatus::Transferring),
            item("2", TransferStatus::Finished),
            item("3", TransferStatus::Failed),
        ]);
        let loaded = q.load();
        assert_eq!(loaded.len(), 2);
        assert_eq!(
            (loaded[0].id.as_str(), loaded[0].status),
            ("1", TransferStatus::Queued)
        );
        assert_eq!(loaded[0].speed, None);
        assert_eq!(loaded[1].status, TransferStatus::Failed);
    }

    #[test]
    fn skips_rows_that_do_not_parse() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("queue.json"), r#"[{"bogus":1}, 4]"#).unwrap();
        assert!(QueueStore::open(dir.path()).load().is_empty());
        std::fs::write(dir.path().join("queue.json"), r#"{"not":"a list"}"#).unwrap();
        assert!(QueueStore::open(dir.path()).load().is_empty());
    }

    #[test]
    fn writes_compact_json_without_speed() {
        let dir = tempfile::tempdir().unwrap();
        QueueStore::open(dir.path()).save_now(&[item("1", TransferStatus::Queued)]);
        let text = std::fs::read_to_string(dir.path().join("queue.json")).unwrap();
        assert!(!text.contains('\n') && !text.contains("speed"));
    }

    #[tokio::test(start_paused = true)]
    async fn background_saves_are_delayed_and_coalesced() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("queue.json");
        let q = QueueStore::open(dir.path());
        q.schedule_save(&[item("1", TransferStatus::Queued)]);
        q.schedule_save(&[
            item("1", TransferStatus::Queued),
            item("2", TransferStatus::Queued),
        ]);
        tokio::time::sleep(Duration::from_millis(1900)).await;
        assert!(!file.exists(), "nothing is written before the delay");
        tokio::time::sleep(Duration::from_millis(200)).await;
        assert_eq!(q.load().len(), 2, "the newest rows win");
        // A later change arms a new timer.
        q.schedule_save(&[item("3", TransferStatus::Queued)]);
        tokio::time::sleep(SAVE_DELAY + Duration::from_millis(10)).await;
        assert_eq!(q.load()[0].id, "3");
    }

    #[test]
    fn an_immediate_save_writes_until_the_final_save() {
        let dir = tempfile::tempdir().unwrap();
        let q = QueueStore::open(dir.path());
        q.save(&[item("now", TransferStatus::Queued)]);
        assert_eq!(q.load()[0].id, "now");
        q.save_now(&[item("final", TransferStatus::Queued)]);
        q.save(&[item("late", TransferStatus::Queued)]);
        assert_eq!(q.load()[0].id, "final");
    }

    #[tokio::test(start_paused = true)]
    async fn the_final_save_wins_over_a_waiting_one() {
        let dir = tempfile::tempdir().unwrap();
        let q = QueueStore::open(dir.path());
        q.schedule_save(&[item("old", TransferStatus::Queued)]);
        q.save_now(&[item("final", TransferStatus::Queued)]);
        q.schedule_save(&[item("late", TransferStatus::Queued)]);
        tokio::time::sleep(SAVE_DELAY * 2).await;
        let loaded = q.load();
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0].id, "final");
    }
}
