//! The transfer queue, ported from `electron/src/main/transfers.ts`.
//!
//! Up to `maxConcurrentTransfers` workers run at once, each on its own pooled connection (never the
//! browse session). Only connection-level errors are retried, with backoff; a retry resumes the item's
//! own partial file. Unfinished items persist across restarts. UI updates are coalesced to 10 Hz, so
//! per-chunk progress never floods IPC.
//!
//! All state sits in one `std::sync::Mutex`, never held across an `.await`: workers lock it briefly
//! to read or change an item, and do the network and disk work without it.

use crate::engine::local_fs::{
    is_plain_name, local_child, local_stat, mark_from_internet, unique_local_name,
};
use crate::engine::session::{
    ask_overwrite, ask_text, CancellationToken, Prompter, RemoteSession, SessionError,
};
use crate::site::{effective_port, new_id};
use crate::store::queue::QueueStore;
use crate::types::{
    AppSettings, FileEntry, OverwriteAction, OverwriteChoice, PromptRequest, QueueUpdate,
    ServerProtocol, Site, TransferDirection, TransferItem, TransferStatus,
};
use crate::util::{permissions, remote_path, Platform};
use async_trait::async_trait;
use futures_util::future::BoxFuture;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, Weak};
use std::time::Duration;
use tokio::runtime::Handle;
use tokio::sync::oneshot;
use tokio::task::JoinHandle;
use tokio::time::Instant;

const MAX_DEPTH: usize = 64;
const IDLE_CLOSE: Duration = Duration::from_secs(60);
const SAVE_DELAY: Duration = crate::store::queue::SAVE_DELAY;
/// UI updates are coalesced to 10 Hz.
const FLUSH_DELAY: Duration = Duration::from_millis(100);
const MAX_RETRY_DELAY_MS: u64 = 30_000;

/// What the transfer manager needs from the app (the controller implements it).
#[async_trait]
pub trait TransferHost: Send + Sync {
    fn settings(&self) -> AppSettings;
    fn site(&self, id: &str) -> Option<Site>;
    /// A new connection for the transfer pool.
    async fn connect_session(&self, site: &Site) -> Result<Arc<dyn RemoteSession>, SessionError>;
    /// The connection used for browsing, if it belongs to `site_id` (used to expand folders).
    fn browse_session(&self, site_id: &str) -> Option<Arc<dyn RemoteSession>>;
    fn prompter(&self) -> Arc<dyn Prompter>;
    fn status(&self, text: String);
    fn error(&self, text: String);
    /// Batched queue changes for the UI.
    fn publish(&self, update: QueueUpdate);
    fn transfer_finished(&self, item: &TransferItem);
}

/// The address a download came from, for Mark-of-the-Web (`sftp://host:22/`).
pub fn source_url(site: &Site) -> String {
    let scheme = match site.server_protocol {
        ServerProtocol::Sftp => "sftp",
        ServerProtocol::Ftp => "ftp",
    };
    format!("{scheme}://{}:{}/", site.host, effective_port(site))
}

/// Ids in the order they were added (JavaScript `Set` order), with O(log n) removal.
#[derive(Default)]
struct OrderedIds {
    next: u64,
    keys: HashMap<String, u64>,
    order: BTreeMap<u64, String>,
}

impl OrderedIds {
    fn insert(&mut self, id: &str) {
        if self.keys.contains_key(id) {
            return;
        }
        self.next += 1;
        self.keys.insert(id.to_owned(), self.next);
        self.order.insert(self.next, id.to_owned());
    }

    fn remove(&mut self, id: &str) -> bool {
        match self.keys.remove(id) {
            Some(k) => {
                self.order.remove(&k);
                true
            }
            None => false,
        }
    }

    fn iter(&self) -> impl Iterator<Item = &String> {
        self.order.values()
    }

    fn is_empty(&self) -> bool {
        self.keys.is_empty()
    }

    fn drain(&mut self) -> Vec<String> {
        self.keys.clear();
        std::mem::take(&mut self.order).into_values().collect()
    }
}

#[derive(Default)]
struct State {
    items: HashMap<String, TransferItem>,
    order: OrderedIds,
    processing: bool,
    /// Queued items in queue order, and the number transferring: kept in step by `track`, so starting
    /// the next item never scans the whole (maybe huge) queue.
    queued: OrderedIds,
    active: usize,
    /// Running items: the run's generation and its cancel token. A finished run removes only its own
    /// entry, so it can never drop the token of a newer run of the same item (multi-threaded runtime).
    aborts: HashMap<String, (u64, CancellationToken)>,
    next_run: u64,
    idle: HashMap<String, Vec<Arc<dyn RemoteSession>>>,
    idle_timer: Option<JoinHandle<()>>,
    retries: HashMap<String, u32>,
    /// Items waiting out a retry delay: id → time they may start again.
    retry_at: HashMap<String, Instant>,
    retry_timer: Option<JoinHandle<()>>,
    /// Items that already got their free retry after failing on a reused pooled connection.
    fresh_retry: HashSet<String>,
    /// Items that have written (part of) their target: a retry resumes it instead of asking.
    wrote_target: HashSet<String>,
    /// Items that wrote to their target before they failed, was stopped or RemoteSSH was closed.
    cut_off: HashSet<String>,
    /// "Apply to all" answers per direction (download, upload).
    overwrite_for_all: [Option<OverwriteChoice>; 2],
    force_overwrite: HashSet<String>,
    /// Downloads someone waits for (`download_now`): they also run while the queue is paused, and are not
    /// saved, since nobody waits for them after a restart.
    waiting: HashMap<String, oneshot::Sender<Result<(), String>>>,
    /// Running items the user removed: dropped once their worker has stopped.
    remove_when_stopped: HashSet<String>,
    dirty: OrderedIds,
    removed: Vec<String>,
    flush_armed: bool,
    save_armed: bool,
}

fn direction_index(d: TransferDirection) -> usize {
    match d {
        TransferDirection::Download => 0,
        TransferDirection::Upload => 1,
    }
}

impl State {
    /// Keeps `queued` and `active` in step with an item's status change.
    fn track(&mut self, id: &str, before: Option<TransferStatus>, after: TransferStatus) {
        if before == Some(after) {
            return;
        }
        match before {
            Some(TransferStatus::Queued) => {
                self.queued.remove(id);
            }
            Some(TransferStatus::Transferring) => self.active -= 1,
            _ => {}
        }
        match after {
            TransferStatus::Queued => self.queued.insert(id),
            TransferStatus::Transferring => self.active += 1,
            _ => {}
        }
    }

    fn forget(&mut self, id: &str) {
        let Some(item) = self.items.remove(id) else {
            return;
        };
        self.order.remove(id);
        self.queued.remove(id);
        if item.status == TransferStatus::Transferring {
            self.active -= 1;
        }
        self.retries.remove(id);
        self.retry_at.remove(id);
        self.fresh_retry.remove(id);
        self.wrote_target.remove(id);
        self.cut_off.remove(id);
        self.force_overwrite.remove(id);
        self.waiting.remove(id);
        self.removed.push(id.to_owned());
    }

    fn all(&self) -> Vec<TransferItem> {
        self.order
            .iter()
            .filter_map(|id| self.items.get(id).cloned())
            .collect()
    }

    /// The rows a restart should bring back.
    fn to_save(&self) -> Vec<TransferItem> {
        let mut items = self.all();
        items.retain(|i| !self.waiting.contains_key(&i.id));
        items
    }
}

struct Inner {
    host: Arc<dyn TransferHost>,
    store: QueueStore,
    runtime: Handle,
    state: Mutex<State>,
    /// Overwrite questions are asked one at a time, so "apply to all" also covers questions already waiting.
    prompt_turn: tokio::sync::Mutex<()>,
    /// Tests: holds a finished run before its cleanup, to force a restart in between.
    #[cfg(test)]
    tail_gate: Mutex<Option<Arc<tokio::sync::Semaphore>>>,
}

/// The transfer queue. Cheap to clone; all clones share one queue.
#[derive(Clone)]
pub struct TransferManager {
    inner: Arc<Inner>,
}

fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

fn file_name(path: &str) -> String {
    Path::new(path)
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.to_owned())
}

fn retry_delay_ms(attempts: u32) -> u64 {
    if attempts >= 15 {
        MAX_RETRY_DELAY_MS
    } else {
        (1000u64 << attempts).min(MAX_RETRY_DELAY_MS)
    }
}

/// Size and modification time of one side of an overwrite question.
#[derive(Clone, Copy)]
struct Side {
    size: Option<u64>,
    modified: Option<i64>,
}

impl TransferManager {
    /// Loads the saved queue. Needs a Tokio runtime (the current one, else Tauri's).
    pub fn new(host: Arc<dyn TransferHost>, store: QueueStore) -> Self {
        let runtime = Handle::try_current()
            .unwrap_or_else(|_| tauri::async_runtime::handle().inner().clone());
        let mut state = State {
            processing: true,
            ..State::default()
        };
        for mut item in store.load() {
            // Unfinished items come back as failed, ready to retry: starting them on their own (with
            // password questions for other sites, or a quickconnect site that is gone) would surprise.
            if item.status == TransferStatus::Queued {
                item.status = TransferStatus::Failed;
                item.error = Some("Interrupted when RemoteSSH quit".into());
            }
            let (id, status) = (item.id.clone(), item.status);
            state.order.insert(&id);
            state.items.insert(id.clone(), item);
            state.track(&id, None, status);
        }
        Self {
            inner: Arc::new(Inner {
                host,
                store,
                runtime,
                state: Mutex::new(state),
                prompt_turn: tokio::sync::Mutex::new(()),
                #[cfg(test)]
                tail_gate: Mutex::new(None),
            }),
        }
    }

    pub fn all(&self) -> Vec<TransferItem> {
        self.inner.lock().all()
    }

    pub fn processing(&self) -> bool {
        self.inner.lock().processing
    }

    /// The whole queue, for a renderer that (re)loads.
    pub fn snapshot(&self) -> QueueUpdate {
        let st = self.inner.lock();
        QueueUpdate {
            upserts: st.all(),
            removed: Vec::new(),
            processing: st.processing,
        }
    }

    // MARK: Enqueue

    pub async fn enqueue_download(
        &self,
        entries: &[FileEntry],
        remote_dir: &str,
        local_dir: &Path,
        site: &Site,
    ) {
        // The folders are listed on the connection that was current when the download started, so a
        // connect to another server meanwhile can't mix in that server's files.
        let session = self.inner.host.browse_session(&site.id);
        for entry in entries {
            let remote = remote_path::join(remote_dir, &entry.name);
            let Some(local) = self.local_target(local_dir, &entry.name) else {
                continue;
            };
            if entry.is_directory {
                if let Some(s) = &session {
                    self.expand_remote(s.as_ref(), remote, local, site, 0).await;
                }
            } else {
                self.inner.add(make(
                    &site.id,
                    TransferDirection::Download,
                    &local,
                    remote,
                    entry.size,
                ));
            }
        }
        self.resume();
    }

    /// Links to folders are not followed (as on the Mac): a link back to a parent folder would otherwise
    /// recurse until the path is too long, queueing every file once per level.
    fn expand_remote<'a>(
        &'a self,
        session: &'a dyn RemoteSession,
        remote: String,
        local: PathBuf,
        site: &'a Site,
        depth: usize,
    ) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            if session.is_closed() {
                return;
            }
            if depth >= MAX_DEPTH {
                return self.inner.host.error(format!(
                    "Skipped {remote}: folders nested more than {MAX_DEPTH} levels deep."
                ));
            }
            if let Err(e) = std::fs::create_dir_all(&local) {
                return self
                    .inner
                    .host
                    .error(format!("Could not list {remote}: {e}"));
            }
            let children = match session.list(&remote).await {
                Ok(c) => c,
                Err(e) => {
                    return self
                        .inner
                        .host
                        .error(format!("Could not list {remote}: {e}"))
                }
            };
            for child in children {
                let r = remote_path::join(&remote, &child.name);
                let Some(l) = self.local_target(&local, &child.name) else {
                    continue;
                };
                if child.is_directory && child.is_link {
                    self.inner
                        .host
                        .status(format!("Skipped {r}: links to folders are not followed."));
                } else if child.is_directory {
                    self.expand_remote(session, r, l, site, depth + 1).await;
                } else {
                    self.inner.add(make(
                        &site.id,
                        TransferDirection::Download,
                        &l,
                        r,
                        child.size,
                    ));
                }
            }
        })
    }

    /// Local path for a name from a server listing; names that would escape the folder or cannot exist
    /// on this OS (`../x`, on Windows `a:b`, `con`) are refused with an error naming them.
    fn local_target(&self, dir: &Path, name: &str) -> Option<PathBuf> {
        let local = local_child(dir, name, Platform::current());
        if local.is_none() {
            self.inner
                .host
                .error(format!("Skipped \"{name}\": not a valid local file name."));
        }
        local
    }

    pub async fn enqueue_upload(&self, local_paths: &[PathBuf], remote_dir: &str, site: &Site) {
        let session = self.inner.host.browse_session(&site.id);
        for local in local_paths {
            let Some(st) = local_stat(local) else {
                continue;
            };
            let Some(name) = self.unicode_name(local) else {
                continue;
            };
            let remote = remote_path::join(remote_dir, &name);
            if st.is_dir {
                let mut seen = HashSet::new();
                self.expand_local(session.as_deref(), local.clone(), remote, site, &mut seen)
                    .await;
            } else {
                self.inner.add(make(
                    &site.id,
                    TransferDirection::Upload,
                    local,
                    remote,
                    Some(st.size),
                ));
            }
        }
        self.resume();
    }

    /// The file name of `local` as text; a name that is not valid Unicode cannot be sent to the server
    /// (or stored in the queue) unchanged, so it is skipped with an error.
    fn unicode_name(&self, local: &Path) -> Option<String> {
        let name = local.file_name()?;
        let text = name.to_str().map(str::to_owned);
        if text.is_none() {
            self.inner.host.error(format!(
                "Skipped {}: the name is not valid Unicode.",
                local.to_string_lossy()
            ));
        }
        text
    }

    /// `seen` holds the real paths of the folders being expanded, so a symlink loop is not followed forever.
    fn expand_local<'a>(
        &'a self,
        session: Option<&'a dyn RemoteSession>,
        local: PathBuf,
        remote: String,
        site: &'a Site,
        seen: &'a mut HashSet<PathBuf>,
    ) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            if session.is_some_and(|s| s.is_closed()) {
                return;
            }
            let Ok(real) = std::fs::canonicalize(&local) else {
                return;
            };
            if seen.contains(&real) {
                return self.inner.host.error(format!(
                    "Skipped {}: it links back to a folder that is already being uploaded.",
                    local.to_string_lossy()
                ));
            }
            seen.insert(real.clone());
            if let Some(s) = session {
                let _ = s.mkdir(&remote).await; // may already exist
            }
            let Ok(read) = std::fs::read_dir(&local) else {
                seen.remove(&real);
                return;
            };
            let mut children: Vec<PathBuf> =
                read.filter_map(|e| e.ok().map(|e| e.path())).collect();
            children.sort();
            for l in children {
                let Some(name) = self.unicode_name(&l) else {
                    continue;
                };
                let r = remote_path::join(&remote, &name);
                let Some(st) = local_stat(&l) else {
                    continue;
                };
                if st.is_dir {
                    self.expand_local(session, l, r, site, seen).await;
                } else {
                    self.inner.add(make(
                        &site.id,
                        TransferDirection::Upload,
                        &l,
                        r,
                        Some(st.size),
                    ));
                }
            }
            seen.remove(&real);
        })
    }

    /// View/Edit re-upload: skips the "file exists" question.
    pub fn enqueue_edited_upload(&self, local: &Path, remote: &str, site: &Site) {
        let size = local_stat(local).map(|s| s.size);
        let item = make(
            &site.id,
            TransferDirection::Upload,
            local,
            remote.to_owned(),
            size,
        );
        self.inner.lock().force_overwrite.insert(item.id.clone());
        self.inner.add(item);
        self.resume();
    }

    /// Downloads one file now, for View/Edit, and waits for it. It is a row of the queue while it runs
    /// (progress, stop, retries of a lost connection) and gone afterwards.
    pub async fn download_now(
        &self,
        site: &Site,
        remote: &str,
        local: &Path,
        size: Option<u64>,
    ) -> Result<(), String> {
        let item = make(
            &site.id,
            TransferDirection::Download,
            local,
            remote.to_owned(),
            size,
        );
        let id = item.id.clone();
        let (done, result) = oneshot::channel();
        self.inner.lock().waiting.insert(id.clone(), done);
        self.inner.add(item);
        self.resume();
        // Dropped unanswered: the row was removed while it waited.
        let result = result
            .await
            .unwrap_or_else(|_| Err("Interrupted by user".into()));
        self.remove(&[id]);
        result
    }

    // MARK: Queue control

    pub fn resume(&self) {
        self.inner.resume();
    }

    pub fn set_processing(&self, on: bool) {
        {
            let mut st = self.inner.lock();
            st.processing = on;
            self.inner.changed(&mut st, None);
        }
        if on {
            self.resume();
        }
    }

    pub fn cancel(&self, ids: &[String]) {
        let st = self.inner.lock();
        for id in ids {
            if let Some((_, t)) = st.aborts.get(id) {
                t.cancel();
            }
        }
    }

    pub fn remove(&self, ids: &[String]) {
        self.inner.remove(ids);
    }

    pub fn retry(&self, ids: &[String]) {
        {
            let mut st = self.inner.lock();
            for id in ids {
                if st.items.get(id).map(|i| i.status) == Some(TransferStatus::Failed) {
                    st.retries.remove(id);
                    st.fresh_retry.remove(id);
                    if st.items.get(id).is_some_and(|i| i.transferred > 0) {
                        st.cut_off.insert(id.clone());
                    }
                    self.inner.set(
                        &mut st,
                        id,
                        |i| {
                            i.error = None;
                            i.transferred = 0;
                        },
                        Some(TransferStatus::Queued),
                    );
                }
            }
        }
        self.resume();
    }

    pub fn clear_finished(&self) {
        let ids: Vec<String> = {
            let st = self.inner.lock();
            st.order
                .iter()
                .filter(|id| st.items.get(*id).map(|i| i.status) == Some(TransferStatus::Finished))
                .cloned()
                .collect()
        };
        self.remove(&ids);
    }

    /// Stops running transfers and marks waiting ones interrupted too, so "stop all" leaves nothing pending.
    pub fn stop_all(&self) {
        let mut st = self.inner.lock();
        st.processing = false;
        let queued: Vec<String> = st.queued.iter().cloned().collect();
        for id in queued {
            self.inner.set(
                &mut st,
                &id,
                |i| i.error = Some("Interrupted by user".into()),
                Some(TransferStatus::Failed),
            );
        }
        st.retry_at.clear();
        for (_, t) in st.aborts.values() {
            t.cancel();
        }
        self.inner.changed(&mut st, None);
    }

    /// Drops pooled connections (after a disconnect, or when the site or the settings changed).
    pub fn close_idle(&self) {
        self.inner.close_idle();
    }

    /// Writes the queue immediately (on quit). Later background saves are dropped.
    pub fn persist(&self) {
        let items = self.inner.lock().to_save();
        self.inner.store.save_now(&items);
    }
}

fn make(
    site_id: &str,
    direction: TransferDirection,
    local: &Path,
    remote: String,
    size: Option<u64>,
) -> TransferItem {
    TransferItem {
        id: new_id(),
        site_id: site_id.to_owned(),
        direction,
        local_path: local.to_string_lossy().into_owned(),
        remote_path: remote,
        size,
        status: TransferStatus::Queued,
        transferred: 0,
        error: None,
        finished_at: None,
        speed: None,
    }
}

impl Inner {
    fn lock(&self) -> MutexGuard<'_, State> {
        // A panic while holding the lock leaves consistent-enough state for a queue; keep going.
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn add(self: &Arc<Self>, item: TransferItem) {
        let mut st = self.lock();
        let (id, status) = (item.id.clone(), item.status);
        st.order.insert(&id);
        st.items.insert(id.clone(), item);
        st.track(&id, None, status);
        self.changed(&mut st, Some(&id));
    }

    /// Changes an item (`patch`, then `status`) and keeps the bookkeeping in step.
    fn set(
        self: &Arc<Self>,
        st: &mut State,
        id: &str,
        patch: impl FnOnce(&mut TransferItem),
        status: Option<TransferStatus>,
    ) {
        let Some(item) = st.items.get_mut(id) else {
            return;
        };
        let before = item.status;
        patch(item);
        if let Some(s) = status {
            item.status = s;
        }
        let after = item.status;
        if after == TransferStatus::Finished {
            item.finished_at = Some(now_ms());
        }
        if after != TransferStatus::Transferring {
            item.speed = None;
        }
        st.track(id, Some(before), after);
        if matches!(after, TransferStatus::Finished | TransferStatus::Failed) {
            st.force_overwrite.remove(id);
            if st.wrote_target.remove(id) {
                st.cut_off.insert(id.to_owned());
            }
            if after == TransferStatus::Finished {
                st.cut_off.remove(id);
            }
            st.fresh_retry.remove(id);
            if let Some(done) = st.waiting.remove(id) {
                let error = st.items.get(id).and_then(|i| i.error.clone());
                let _ = done.send(error.map_or(Ok(()), Err));
            }
        }
        self.changed(st, Some(id));
    }

    fn remove(self: &Arc<Self>, ids: &[String]) {
        let mut st = self.lock();
        for id in ids {
            if let Some((_, t)) = st.aborts.get(id) {
                t.cancel();
            }
            if st.items.get(id).map(|i| i.status) == Some(TransferStatus::Transferring) {
                st.remove_when_stopped.insert(id.clone());
                continue;
            }
            st.forget(id);
        }
        self.changed(&mut st, None);
    }

    fn resume(self: &Arc<Self>) {
        // Read before taking the lock: the host may hold its own lock while calling into the queue.
        let max = self.host.settings().max_concurrent_transfers as usize;
        let mut st = self.lock();
        if st.queued.is_empty() && st.active == 0 {
            // "Apply to all" answers belong to the batch that is running; a later batch is asked again.
            st.overwrite_for_all = [None, None];
            self.schedule_idle_close(&mut st);
        }
        let free = if st.processing {
            max.saturating_sub(st.active)
        } else {
            0
        };
        if free == 0 && st.waiting.is_empty() {
            return;
        }
        let now = Instant::now();
        let due = |id: &String| st.retry_at.get(id).is_none_or(|due| *due <= now);
        // Someone waits for these: they start at once, also while the queue is paused or full.
        let mut start: Vec<String> = st
            .waiting
            .keys()
            .filter(|id| {
                st.items.get(*id).map(|i| i.status) == Some(TransferStatus::Queued) && due(id)
            })
            .cloned()
            .collect();
        start.extend(
            st.queued
                .iter()
                .filter(|id| !st.waiting.contains_key(*id) && due(id))
                .take(free)
                .cloned(),
        );
        for id in start {
            st.retry_at.remove(&id);
            let cancel = CancellationToken::new();
            st.next_run += 1;
            let run = st.next_run;
            st.aborts.insert(id.clone(), (run, cancel.clone()));
            self.set(&mut st, &id, |_| {}, Some(TransferStatus::Transferring));
            let inner = Arc::clone(self);
            self.runtime
                .spawn(async move { inner.run(id, run, cancel).await });
        }
        self.schedule_retry_wake(&mut st);
    }

    /// Wakes the queue when the earliest retry delay has passed.
    fn schedule_retry_wake(self: &Arc<Self>, st: &mut State) {
        if let Some(t) = st.retry_timer.take() {
            t.abort();
        }
        if st.retry_at.is_empty() || (!st.processing && st.waiting.is_empty()) {
            return;
        }
        let Some(next) = st.retry_at.values().min().copied() else {
            return;
        };
        let weak = Arc::downgrade(self);
        st.retry_timer = Some(self.runtime.spawn(async move {
            tokio::time::sleep_until(next + Duration::from_millis(10)).await;
            if let Some(inner) = weak.upgrade() {
                inner.lock().retry_timer = None;
                inner.resume();
            }
        }));
    }

    /// Pooled connections are closed a minute after the queue ran empty.
    fn schedule_idle_close(self: &Arc<Self>, st: &mut State) {
        if st.idle_timer.is_some() || st.idle.is_empty() {
            return;
        }
        let weak = Arc::downgrade(self);
        st.idle_timer = Some(self.runtime.spawn(async move {
            tokio::time::sleep(IDLE_CLOSE).await;
            if let Some(inner) = weak.upgrade() {
                let idle = {
                    let mut st = inner.lock();
                    st.idle_timer = None;
                    st.queued.is_empty() && st.active == 0
                };
                if idle {
                    inner.close_idle();
                }
            }
        }));
    }

    fn close_idle(&self) {
        let pools: Vec<Arc<dyn RemoteSession>> = {
            let mut st = self.lock();
            if let Some(t) = st.idle_timer.take() {
                t.abort();
            }
            st.idle.drain().flat_map(|(_, pool)| pool).collect()
        };
        for s in pools {
            self.runtime.spawn(async move { s.close().await });
        }
    }

    /// A pooled connection (`true` = reused) or a new one.
    async fn acquire(&self, site: &Site) -> Result<(Arc<dyn RemoteSession>, bool), SessionError> {
        {
            let mut st = self.lock();
            if let Some(t) = st.idle_timer.take() {
                t.abort();
            }
            if let Some(pool) = st.idle.get_mut(&site.id) {
                while let Some(s) = pool.pop() {
                    if !s.is_closed() {
                        return Ok((s, true));
                    }
                }
            }
        }
        Ok((self.host.connect_session(site).await?, false))
    }

    fn release(&self, session: Arc<dyn RemoteSession>, site_id: &str) {
        if session.is_closed() {
            return;
        }
        self.lock()
            .idle
            .entry(site_id.to_owned())
            .or_default()
            .push(session);
    }

    async fn run(self: Arc<Self>, id: String, run: u64, cancel: CancellationToken) {
        let Some(item) = self.lock().items.get(&id).cloned() else {
            return;
        };
        match self.host.site(&item.site_id) {
            Some(site) => self.work(&id, &site, &cancel).await,
            None => {
                let mut st = self.lock();
                self.set(
                    &mut st,
                    &id,
                    |i| {
                        i.error = Some(
                            "Site no longer exists (quickconnect sites are not kept after a restart)"
                                .into(),
                        )
                    },
                    Some(TransferStatus::Failed),
                );
            }
        }
        #[cfg(test)]
        {
            let gate = self.tail_gate.lock().unwrap().clone();
            if let Some(g) = gate {
                g.acquire().await.expect("gate").forget();
            }
        }
        // Only this run's own entry: once the outcome above was set, another thread may already have
        // restarted the item (resume, retry) with a new token that Stop All must still reach.
        let stopped = {
            let mut st = self.lock();
            if st.aborts.get(&id).is_some_and(|(r, _)| *r == run) {
                st.aborts.remove(&id);
                st.remove_when_stopped.remove(&id)
            } else {
                false
            }
        };
        if stopped {
            self.remove(std::slice::from_ref(&id));
        }
        self.resume();
    }

    /// One attempt at one item; failures are sorted into cancelled, permanent and retried.
    async fn work(self: &Arc<Self>, id: &str, site: &Site, cancel: &CancellationToken) {
        let mut session: Option<Arc<dyn RemoteSession>> = None;
        let mut reused = false;
        let result = self
            .attempt(id, site, cancel, &mut session, &mut reused)
            .await;
        let Err(e) = result else {
            return;
        };
        let name = self
            .lock()
            .items
            .get(id)
            .map(|i| file_name(&i.local_path))
            .unwrap_or_default();
        let message = e.to_string();
        if e.is_cancelled() || cancel.is_cancelled() {
            // e.g. "Interrupted by user", or a password prompt / host key the user declined (not retried).
            let text = if e.is_cancelled() {
                message
            } else {
                "Interrupted by user".to_owned()
            };
            if let Some(s) = session {
                self.release(s, &site.id);
            }
            let mut st = self.lock();
            self.set(
                &mut st,
                id,
                |i| i.error = Some(text),
                Some(TransferStatus::Failed),
            );
            return;
        }
        if e.is_permanent() {
            // Permission denied, no such file, disk full, login rejected: trying again can't help.
            if let Some(s) = session {
                self.release(s, &site.id);
            }
            self.host.error(format!("{name}: {message}"));
            let mut st = self.lock();
            self.set(
                &mut st,
                id,
                |i| i.error = Some(message),
                Some(TransferStatus::Failed),
            );
            return;
        }
        // Connection-level failures: drop the session (in the background, so nothing is awaited between
        // the cancel check and the outcome) and retry.
        if let Some(s) = session {
            self.runtime.spawn(async move { s.close().await });
        }
        let max = self.host.settings().retry_count;
        let mut st = self.lock();
        // Checked under the lock Stop All and remove take: a stop that came in after the error was seen
        // must not put the item back in the queue.
        if cancel.is_cancelled() {
            self.set(
                &mut st,
                id,
                |i| i.error = Some("Interrupted by user".into()),
                Some(TransferStatus::Failed),
            );
            return;
        }
        if reused && !st.fresh_retry.contains(id) {
            // The server may have closed an idle pooled connection: one free try on a new connection.
            st.fresh_retry.insert(id.to_owned());
            self.set(&mut st, id, |_| {}, Some(TransferStatus::Queued));
            return;
        }
        let attempts = st.retries.get(id).copied().unwrap_or(0);
        if attempts < max {
            st.retries.insert(id.to_owned(), attempts + 1);
            let delay = retry_delay_ms(attempts);
            st.retry_at
                .insert(id.to_owned(), Instant::now() + Duration::from_millis(delay));
            self.set(&mut st, id, |_| {}, Some(TransferStatus::Queued));
            drop(st);
            self.host.status(format!(
                "Retrying {name} in {} s ({}/{max}): {message}",
                delay / 1000,
                attempts + 1
            ));
        } else {
            self.set(
                &mut st,
                id,
                |i| i.error = Some(message.clone()),
                Some(TransferStatus::Failed),
            );
            drop(st);
            self.host.error(format!("{name}: {message}"));
        }
    }

    async fn attempt(
        self: &Arc<Self>,
        id: &str,
        site: &Site,
        cancel: &CancellationToken,
        session_out: &mut Option<Arc<dyn RemoteSession>>,
        reused_out: &mut bool,
    ) -> Result<(), SessionError> {
        let (session, reused) = self.acquire(site).await?;
        *session_out = Some(Arc::clone(&session));
        *reused_out = reused;
        if cancel.is_cancelled() {
            return Err(SessionError::cancelled());
        }
        let Some(offset) = self.resolve_conflict(id, session.as_ref(), cancel).await? else {
            let mut st = self.lock();
            self.set(
                &mut st,
                id,
                |i| i.error = Some("Skipped".into()),
                Some(TransferStatus::Finished),
            );
            drop(st);
            *session_out = None;
            self.release(session, &site.id);
            return Ok(());
        };
        let item = {
            let mut st = self.lock();
            st.wrote_target.insert(id.to_owned());
            st.items.get(id).cloned()
        };
        let Some(item) = item else {
            return Err(SessionError::cancelled());
        };
        let started = Instant::now();
        let weak = Arc::downgrade(self);
        let item_id = id.to_owned();
        let progress = move |transferred: u64| {
            if let Some(inner) = weak.upgrade() {
                inner.progress(&item_id, transferred, offset, started);
            }
        };
        let local = PathBuf::from(&item.local_path);
        match item.direction {
            TransferDirection::Download => {
                if let Some(dir) = local.parent() {
                    tokio::fs::create_dir_all(dir).await?;
                }
                session
                    .download(&item.remote_path, &local, offset, cancel.clone(), &progress)
                    .await?;
            }
            TransferDirection::Upload => {
                session
                    .upload(&local, &item.remote_path, offset, cancel.clone(), &progress)
                    .await?;
            }
        }
        let finished = {
            let mut st = self.lock();
            self.set(
                &mut st,
                id,
                |i| {
                    if let Some(size) = i.size {
                        i.transferred = size;
                    }
                    i.error = None;
                },
                Some(TransferStatus::Finished),
            );
            st.items.get(id).cloned()
        };
        *session_out = None;
        self.release(session, &site.id);
        if let Some(item) = finished {
            if item.direction == TransferDirection::Download {
                mark_from_internet(Path::new(&item.local_path), &source_url(site));
            }
            self.host.transfer_finished(&item);
        }
        Ok(())
    }

    fn progress(self: &Arc<Self>, id: &str, transferred: u64, offset: u64, started: Instant) {
        let mut st = self.lock();
        let Some(item) = st.items.get_mut(id) else {
            return;
        };
        item.transferred = transferred;
        let elapsed = started.elapsed().as_secs_f64();
        if elapsed > 0.5 {
            item.speed = Some((transferred.saturating_sub(offset) as f64 / elapsed).round() as u64);
        }
        st.dirty.insert(id);
        self.schedule_flush(&mut st);
    }

    /// The resume offset (0 = from scratch), or `None` to skip the file.
    async fn resolve_conflict(
        self: &Arc<Self>,
        id: &str,
        session: &dyn RemoteSession,
        cancel: &CancellationToken,
    ) -> Result<Option<u64>, SessionError> {
        let (item, own_partial, cut_off, forced) = {
            let st = self.lock();
            let Some(item) = st.items.get(id).cloned() else {
                return Err(SessionError::cancelled());
            };
            (
                item,
                st.wrote_target.contains(id),
                st.cut_off.contains(id),
                st.force_overwrite.contains(id),
            )
        };
        if forced && !own_partial {
            return Ok(Some(0));
        }
        let local_path = PathBuf::from(&item.local_path);
        let (source, target) = match item.direction {
            TransferDirection::Download => {
                let Some(local) = local_stat(&local_path) else {
                    return Ok(Some(0));
                };
                let remote = session.stat(&item.remote_path).await?;
                (
                    Side {
                        size: remote.and_then(|r| r.size).or(item.size),
                        modified: remote.and_then(|r| r.modified),
                    },
                    Side {
                        size: Some(local.size),
                        modified: Some(local.modified),
                    },
                )
            }
            TransferDirection::Upload => {
                let Some(remote) = session.stat(&item.remote_path).await? else {
                    return Ok(Some(0));
                };
                let local = local_stat(&local_path);
                (
                    Side {
                        size: local.map(|l| l.size).or(item.size),
                        modified: local.map(|l| l.modified),
                    },
                    Side {
                        size: remote.size,
                        modified: remote.modified,
                    },
                )
            }
        };

        let settings = self.host.settings();
        let mut action = match item.direction {
            TransferDirection::Download => settings.default_overwrite_download,
            TransferDirection::Upload => settings.default_overwrite_upload,
        };
        // A retry continues the file this item already started instead of asking about it.
        if own_partial {
            action = OverwriteAction::Resume;
        }
        let mut new_name: Option<String> = None;
        let choice = match action {
            OverwriteAction::Ask => {
                let answer = {
                    let _turn = self.prompt_turn.lock().await;
                    if cancel.is_cancelled() {
                        return Err(SessionError::cancelled());
                    }
                    // Re-read: an earlier question may have been answered with "apply to all" while this one waited.
                    let all = self.lock().overwrite_for_all[direction_index(item.direction)];
                    match all {
                        Some(choice) => Some((choice, None)),
                        None => {
                            let (source_name, target_name) = match item.direction {
                                TransferDirection::Download => {
                                    (item.remote_path.clone(), item.local_path.clone())
                                }
                                TransferDirection::Upload => {
                                    (item.local_path.clone(), item.remote_path.clone())
                                }
                            };
                            let prompter = self.host.prompter();
                            ask_overwrite(
                                prompter.as_ref(),
                                PromptRequest::Overwrite {
                                    direction: item.direction,
                                    source: source_name,
                                    target: target_name,
                                    source_size: source.size,
                                    target_size: target.size,
                                    source_modified: source.modified,
                                    target_modified: target.modified,
                                },
                            )
                            .await
                            .map(|a| {
                                // Recorded before the next question in turn reads it.
                                if a.apply_to_all {
                                    self.lock().overwrite_for_all
                                        [direction_index(item.direction)] = Some(a.action);
                                }
                                (a.action, a.new_name)
                            })
                        }
                    }
                };
                let Some((choice, name)) = answer else {
                    return Ok(None);
                };
                new_name = name;
                choice
            }
            OverwriteAction::Overwrite => OverwriteChoice::Overwrite,
            OverwriteAction::OverwriteIfNewer => OverwriteChoice::OverwriteIfNewer,
            OverwriteAction::OverwriteIfDifferentSize => OverwriteChoice::OverwriteIfDifferentSize,
            OverwriteAction::Resume => OverwriteChoice::Resume,
            OverwriteAction::Rename => OverwriteChoice::Rename,
            OverwriteAction::Skip => OverwriteChoice::Skip,
        };

        Ok(match choice {
            OverwriteChoice::Overwrite => Some(0),
            OverwriteChoice::Skip => None,
            OverwriteChoice::OverwriteIfDifferentSize => {
                if source.size == target.size {
                    None
                } else {
                    Some(0)
                }
            }
            OverwriteChoice::OverwriteIfNewer => match (source.modified, target.modified) {
                (Some(s), Some(t)) if s <= t => None,
                _ => Some(0),
            },
            OverwriteChoice::Resume => match (source.size, target.size) {
                // Resume only when the target is a shorter prefix; equal size = already complete.
                // Not for an upload that was cut off over SFTP: the server may have written its last blocks
                // out of order and left a gap before them. `upload` writes the end again.
                (Some(s), Some(t))
                    if t == s
                        && s > 0
                        && (own_partial || cut_off)
                        && item.direction == TransferDirection::Upload
                        && session.site().server_protocol == ServerProtocol::Sftp =>
                {
                    Some(t)
                }
                (Some(s), Some(t)) if t == s => None,
                (Some(s), Some(t)) if t < s => Some(t),
                _ => Some(0),
            },
            OverwriteChoice::Rename => {
                if self.rename_target(&item, session, new_name).await? {
                    Some(0)
                } else {
                    None
                }
            }
        })
    }

    /// "Rename": a download takes a free local name; an upload asks for (or takes) a remote name that
    /// must not exist yet. Never overwrites. `false`: no name given, skip the file.
    async fn rename_target(
        self: &Arc<Self>,
        item: &TransferItem,
        session: &dyn RemoteSession,
        new_name: Option<String>,
    ) -> Result<bool, SessionError> {
        match item.direction {
            TransferDirection::Download => {
                // The dialog suggests the existing name; keeping it (or naming another existing file)
                // must not overwrite.
                let current = PathBuf::from(&item.local_path);
                let dir = current.parent().unwrap_or_else(|| Path::new(""));
                let target = new_name
                    .filter(|n| !n.is_empty())
                    .and_then(|n| local_child(dir, &n, Platform::current()))
                    .unwrap_or_else(|| current.clone());
                let target = if local_stat(&target).is_some() {
                    unique_local_name(&target)
                } else {
                    target
                };
                let path = target.to_string_lossy().into_owned();
                let mut st = self.lock();
                self.set(&mut st, &item.id, |i| i.local_path = path, None);
            }
            TransferDirection::Upload => {
                let name = match new_name {
                    Some(n) => Some(n),
                    None => {
                        let prompter = self.host.prompter();
                        ask_text(
                            prompter.as_ref(),
                            PromptRequest::Text {
                                title: "Rename file".into(),
                                message: "Enter a new name for the remote file:".into(),
                                initial: remote_path::name(&item.remote_path),
                            },
                        )
                        .await
                    }
                };
                let Some(name) = name.filter(|n| !n.is_empty()) else {
                    return Ok(false);
                };
                if !is_plain_name(&name) {
                    return Err(SessionError::Cancelled(format!(
                        "\"{name}\" is not a valid file name."
                    )));
                }
                let target = remote_path::join(&remote_path::parent(&item.remote_path), &name);
                if session.stat(&target).await?.is_some() {
                    return Err(SessionError::Cancelled(format!(
                        "{target} already exists; choose another name."
                    )));
                }
                let mut st = self.lock();
                self.set(&mut st, &item.id, |i| i.remote_path = target, None);
            }
        }
        Ok(true)
    }

    // MARK: Publishing

    fn changed(self: &Arc<Self>, st: &mut State, id: Option<&str>) {
        if let Some(id) = id {
            st.dirty.insert(id);
        }
        self.schedule_flush(st);
        if !st.save_armed {
            st.save_armed = true;
            let weak = Arc::downgrade(self);
            self.runtime.spawn(async move {
                tokio::time::sleep(SAVE_DELAY).await;
                if let Some(inner) = weak.upgrade() {
                    let items = {
                        let mut st = inner.lock();
                        st.save_armed = false;
                        st.to_save()
                    };
                    inner.store.save(&items);
                }
            });
        }
    }

    fn schedule_flush(self: &Arc<Self>, st: &mut State) {
        if st.flush_armed {
            return;
        }
        st.flush_armed = true;
        let weak: Weak<Self> = Arc::downgrade(self);
        self.runtime.spawn(async move {
            tokio::time::sleep(FLUSH_DELAY).await;
            if let Some(inner) = weak.upgrade() {
                inner.flush();
            }
        });
    }

    fn flush(&self) {
        let update = {
            let mut st = self.lock();
            st.flush_armed = false;
            let dirty = st.dirty.drain();
            QueueUpdate {
                upserts: dirty
                    .iter()
                    .filter_map(|id| st.items.get(id).cloned())
                    .collect(),
                removed: std::mem::take(&mut st.removed),
                processing: st.processing,
            }
        };
        self.host.publish(update);
    }
}

/// `mode` with the setuid, setgid and sticky bits `entry` has now.
fn keep_special(mode: u32, entry: &FileEntry) -> u32 {
    mode | (permissions::parse(&entry.permissions).unwrap_or(0) & permissions::SPECIAL)
}

/// Recursive chmod for the remote pane. Children are changed before their folder, so a mode without x on
/// the folder can't lock the walk out; folders keep x wherever r is set (`folder_mode`), so e.g. 644 for
/// "everything" leaves them openable (755). Links to folders are changed, not followed.
///
/// setuid, setgid and sticky belong to the item they were set on: what is below a folder keeps its own, and
/// so do several items changed together unless the mode names them.
pub async fn chmod_entries(
    session: &dyn RemoteSession,
    dir: &str,
    entries: &[FileEntry],
    mode: u32,
    recursive: bool,
) -> Result<(), SessionError> {
    fn apply<'a>(
        s: &'a dyn RemoteSession,
        path: String,
        is_dir: bool,
        mode: u32,
        recursive: bool,
    ) -> BoxFuture<'a, Result<(), SessionError>> {
        Box::pin(async move {
            if is_dir && recursive {
                for c in s.list(&path).await? {
                    let child = remote_path::join(&path, &c.name);
                    let own = keep_special(mode & !permissions::SPECIAL, &c);
                    apply(s, child, c.is_directory && !c.is_link, own, recursive).await?;
                }
            }
            let m = if is_dir && recursive {
                permissions::folder_mode(mode)
            } else {
                mode
            };
            s.chmod(&path, m).await
        })
    }
    for e in entries {
        let p = remote_path::join(dir, &e.name);
        let mode = if entries.len() > 1 && mode & permissions::SPECIAL == 0 {
            keep_special(mode, e)
        } else {
            mode
        };
        apply(session, p, e.is_directory && !e.is_link, mode, recursive).await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::session::{CancellationToken, RemoteStat};
    use crate::site::{make_site, SiteFields};
    use crate::types::{PromptRequest, TransferDirection, TransferStatus};
    use serde_json::{json, Value};
    use std::collections::{HashMap, VecDeque};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Mutex;
    use std::time::Duration;
    use tokio::sync::Notify;
    use tokio::time::Instant;

    type ListFn = Box<dyn Fn(&str) -> Vec<FileEntry> + Send + Sync>;

    /// What every fake connection to the one fake server shares.
    #[derive(Default)]
    struct Server {
        /// Downloads wait for `release` (or cancellation) and write "x", and `stat` says size 1, like
        /// the TypeScript fake. Off: real in-memory files.
        gated: bool,
        release: Notify,
        files: Mutex<HashMap<String, Vec<u8>>>,
        list: Mutex<Option<ListFn>>,
        listed: Mutex<Vec<String>>,
        /// The next download stops with a connection error halfway.
        fail_at_half: AtomicBool,
        /// The next download fails at once with a permanent error.
        fail_permanent: AtomicBool,
        /// `close` waits for `close_release`.
        gate_close: bool,
        close_release: Notify,
        /// Offsets downloads and uploads started at.
        offsets: Mutex<Vec<u64>>,
        chmods: Mutex<Vec<(String, u32)>>,
        /// Downloads report progress one byte per millisecond.
        slow: bool,
    }

    struct Fake {
        site: Site,
        closed: AtomicBool,
        server: Arc<Server>,
    }

    impl Fake {
        fn new(site: &Site, server: &Arc<Server>) -> Arc<Self> {
            Arc::new(Self {
                site: site.clone(),
                closed: AtomicBool::new(false),
                server: Arc::clone(server),
            })
        }
    }

    #[async_trait]
    impl RemoteSession for Fake {
        fn site(&self) -> &Site {
            &self.site
        }
        fn secure(&self) -> bool {
            true
        }
        fn is_closed(&self) -> bool {
            self.closed.load(Ordering::SeqCst)
        }
        async fn close(&self) {
            if self.server.gate_close {
                self.server.close_release.notified().await;
            }
            self.closed.store(true, Ordering::SeqCst);
        }
        async fn pwd(&self) -> Result<String, SessionError> {
            Ok("/".into())
        }
        async fn list(&self, path: &str) -> Result<Vec<FileEntry>, SessionError> {
            self.server.listed.lock().unwrap().push(path.into());
            Ok(match &*self.server.list.lock().unwrap() {
                Some(f) => f(path),
                None => Vec::new(),
            })
        }
        async fn stat(&self, path: &str) -> Result<Option<RemoteStat>, SessionError> {
            if self.server.gated {
                return Ok(Some(RemoteStat {
                    size: Some(1),
                    modified: Some(0),
                }));
            }
            Ok(self
                .server
                .files
                .lock()
                .unwrap()
                .get(path)
                .map(|d| RemoteStat {
                    size: Some(d.len() as u64),
                    modified: Some(0),
                }))
        }
        async fn mkdir(&self, _: &str) -> Result<(), SessionError> {
            Ok(())
        }
        async fn rename(&self, _: &str, _: &str) -> Result<(), SessionError> {
            Ok(())
        }
        async fn delete_file(&self, _: &str) -> Result<(), SessionError> {
            Ok(())
        }
        async fn remove_directory(&self, _: &str) -> Result<(), SessionError> {
            Ok(())
        }
        async fn chmod(&self, path: &str, mode: u32) -> Result<(), SessionError> {
            self.server.chmods.lock().unwrap().push((path.into(), mode));
            Ok(())
        }
        async fn raw_command(&self, _: &str) -> Result<String, SessionError> {
            Ok(String::new())
        }
        async fn download(
            &self,
            remote: &str,
            local: &Path,
            offset: u64,
            cancel: CancellationToken,
            progress: &(dyn Fn(u64) + Send + Sync),
        ) -> Result<(), SessionError> {
            self.server.offsets.lock().unwrap().push(offset);
            if self.server.fail_permanent.swap(false, Ordering::SeqCst) {
                return Err(SessionError::Permanent("Permission denied".into()));
            }
            if self.server.gated {
                tokio::select! {
                    _ = self.server.release.notified() => {
                        std::fs::write(local, "x")?;
                        return Ok(());
                    }
                    _ = cancel.cancelled() => return Err(SessionError::cancelled()),
                }
            }
            let data = self
                .server
                .files
                .lock()
                .unwrap()
                .get(remote)
                .cloned()
                .ok_or_else(|| SessionError::Permanent("No such file".into()))?;
            let mut file = if offset == 0 {
                std::fs::File::create(local)?
            } else {
                let f = std::fs::OpenOptions::new().append(true).open(local)?;
                assert_eq!(f.metadata()?.len(), offset, "resumes at the partial size");
                f
            };
            use std::io::Write;
            let half = data.len() as u64 / 2;
            for pos in offset..data.len() as u64 {
                if cancel.is_cancelled() {
                    return Err(SessionError::cancelled());
                }
                if pos == half && self.server.fail_at_half.swap(false, Ordering::SeqCst) {
                    return Err(SessionError::Transient("Connection reset".into()));
                }
                file.write_all(&data[pos as usize..pos as usize + 1])?;
                progress(pos + 1);
                if self.server.slow {
                    tokio::time::sleep(Duration::from_millis(1)).await;
                }
            }
            Ok(())
        }
        async fn upload(
            &self,
            local: &Path,
            remote: &str,
            offset: u64,
            _cancel: CancellationToken,
            progress: &(dyn Fn(u64) + Send + Sync),
        ) -> Result<(), SessionError> {
            self.server.offsets.lock().unwrap().push(offset);
            let data = std::fs::read(local)?;
            progress(data.len() as u64);
            self.server
                .files
                .lock()
                .unwrap()
                .insert(remote.into(), data);
            Ok(())
        }
    }

    #[derive(Default)]
    struct Answers {
        answers: Mutex<VecDeque<Value>>,
        asked: Mutex<Vec<PromptRequest>>,
    }

    #[async_trait]
    impl Prompter for Answers {
        async fn ask(&self, req: PromptRequest) -> Value {
            self.asked.lock().unwrap().push(req);
            self.answers
                .lock()
                .unwrap()
                .pop_front()
                .unwrap_or(Value::Null)
        }
    }

    struct Host {
        site: Site,
        settings: AppSettings,
        server: Arc<Server>,
        browse: Arc<Fake>,
        connect_error: Option<SessionError>,
        connects: Mutex<Vec<Instant>>,
        sessions: Mutex<Vec<Arc<Fake>>>,
        prompter: Arc<Answers>,
        statuses: Mutex<Vec<String>>,
        errors: Mutex<Vec<String>>,
        published: Mutex<Vec<(Instant, QueueUpdate)>>,
        finished: Mutex<Vec<TransferItem>>,
    }

    #[async_trait]
    impl TransferHost for Host {
        fn settings(&self) -> AppSettings {
            self.settings.clone()
        }
        fn site(&self, _: &str) -> Option<Site> {
            Some(self.site.clone())
        }
        async fn connect_session(
            &self,
            site: &Site,
        ) -> Result<Arc<dyn RemoteSession>, SessionError> {
            self.connects.lock().unwrap().push(Instant::now());
            if let Some(e) = &self.connect_error {
                return Err(e.clone());
            }
            let s = Fake::new(site, &self.server);
            self.sessions.lock().unwrap().push(Arc::clone(&s));
            Ok(s)
        }
        fn browse_session(&self, _: &str) -> Option<Arc<dyn RemoteSession>> {
            Some(self.browse.clone())
        }
        fn prompter(&self) -> Arc<dyn Prompter> {
            self.prompter.clone()
        }
        fn status(&self, text: String) {
            self.statuses.lock().unwrap().push(text);
        }
        fn error(&self, text: String) {
            self.errors.lock().unwrap().push(text);
        }
        fn publish(&self, update: QueueUpdate) {
            self.published
                .lock()
                .unwrap()
                .push((Instant::now(), update));
        }
        fn transfer_finished(&self, item: &TransferItem) {
            self.finished.lock().unwrap().push(item.clone());
        }
    }

    #[derive(Default)]
    struct Opts {
        server: Server,
        connect_error: Option<SessionError>,
        answers: Vec<Value>,
        settings: Option<AppSettings>,
        dir: Option<tempfile::TempDir>,
    }

    struct T {
        dir: tempfile::TempDir,
        site: Site,
        host: Arc<Host>,
        manager: TransferManager,
    }

    impl T {
        fn path(&self, name: &str) -> PathBuf {
            self.dir.path().join(name)
        }
        fn connects(&self) -> usize {
            self.host.connects.lock().unwrap().len()
        }
        fn prompts(&self) -> usize {
            self.host.prompter.asked.lock().unwrap().len()
        }
        fn errors(&self) -> Vec<String> {
            self.host.errors.lock().unwrap().clone()
        }
        fn statuses(&self) -> Vec<(TransferStatus, Option<String>)> {
            self.manager
                .all()
                .into_iter()
                .map(|i| (i.status, i.error))
                .collect()
        }
    }

    fn setup(opts: Opts) -> T {
        let dir = opts.dir.unwrap_or_else(|| tempfile::tempdir().unwrap());
        let site = make_site(SiteFields {
            host: Some("h".into()),
            ..Default::default()
        });
        let server = Arc::new(opts.server);
        let host = Arc::new(Host {
            browse: Fake::new(&site, &server),
            site: site.clone(),
            settings: opts.settings.unwrap_or(AppSettings {
                max_concurrent_transfers: 1,
                ..AppSettings::default()
            }),
            server,
            connect_error: opts.connect_error,
            connects: Mutex::default(),
            sessions: Mutex::default(),
            prompter: Arc::new(Answers {
                answers: Mutex::new(opts.answers.into()),
                asked: Mutex::default(),
            }),
            statuses: Mutex::default(),
            errors: Mutex::default(),
            published: Mutex::default(),
            finished: Mutex::default(),
        });
        let manager = TransferManager::new(host.clone(), QueueStore::open(dir.path()));
        T {
            dir,
            site,
            host,
            manager,
        }
    }

    fn settings(max: u32, retries: u32) -> Option<AppSettings> {
        Some(AppSettings {
            max_concurrent_transfers: max,
            retry_count: retries,
            ..AppSettings::default()
        })
    }

    fn gated() -> Server {
        Server {
            gated: true,
            ..Server::default()
        }
    }

    fn entry(name: &str) -> FileEntry {
        sized(name, 1)
    }

    fn sized(name: &str, size: u64) -> FileEntry {
        FileEntry {
            name: name.into(),
            is_directory: false,
            is_link: false,
            size: Some(size),
            modified: None,
            permissions: String::new(),
            owner: String::new(),
            group: String::new(),
        }
    }

    fn dir_entry(name: &str, is_link: bool) -> FileEntry {
        FileEntry {
            is_directory: true,
            is_link,
            size: None,
            ..entry(name)
        }
    }

    fn answer(action: &str, all: bool, new_name: Option<&str>) -> Value {
        let mut v = json!({ "action": action, "applyToAll": all });
        if let Some(n) = new_name {
            v["newName"] = json!(n);
        }
        v
    }

    /// Lets the spawned workers run (the clock is paused, so this is instant).
    async fn settle() {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }

    // Ported 1:1 from the `TransferManager` block of electron/tests/core.test.ts.

    #[tokio::test(start_paused = true)]
    async fn never_writes_outside_the_chosen_folder_for_hostile_names() {
        let t = setup(Opts {
            server: gated(),
            ..Opts::default()
        });
        let local = t.path("dl");
        t.manager
            .enqueue_download(&[entry("../evil"), entry("ok.txt")], "/", &local, &t.site)
            .await;
        let paths: Vec<String> = t.manager.all().into_iter().map(|i| i.local_path).collect();
        assert_eq!(paths, [local.join("ok.txt").to_string_lossy()]);
        assert!(t.errors()[0].contains("../evil"), "{:?}", t.errors());
    }

    #[tokio::test(start_paused = true)]
    async fn removes_a_running_transfer_once_it_has_stopped() {
        let t = setup(Opts {
            server: gated(),
            ..Opts::default()
        });
        t.manager
            .enqueue_download(&[entry("a.txt")], "/", t.dir.path(), &t.site)
            .await;
        settle().await;
        let item = t.manager.all().remove(0);
        assert_eq!(item.status, TransferStatus::Transferring);
        t.manager.remove(&[item.id]);
        settle().await;
        assert!(t.manager.all().is_empty());
    }

    #[tokio::test(start_paused = true)]
    async fn does_not_retry_a_connection_the_user_cancelled() {
        let t = setup(Opts {
            connect_error: Some(SessionError::Cancelled("Connection cancelled.".into())),
            ..Opts::default()
        });
        t.manager
            .enqueue_download(&[entry("a.txt")], "/", t.dir.path(), &t.site)
            .await;
        settle().await;
        assert_eq!(t.connects(), 1);
        assert_eq!(
            t.statuses(),
            [(TransferStatus::Failed, Some("Connection cancelled.".into()))]
        );
    }

    #[tokio::test(start_paused = true)]
    async fn stop_all_also_interrupts_waiting_transfers() {
        let t = setup(Opts {
            server: gated(),
            ..Opts::default()
        });
        t.manager
            .enqueue_download(
                &[entry("a.txt"), entry("b.txt")],
                "/",
                t.dir.path(),
                &t.site,
            )
            .await;
        settle().await;
        let st: Vec<_> = t.statuses().into_iter().map(|s| s.0).collect();
        assert_eq!(st, [TransferStatus::Transferring, TransferStatus::Queued]);
        t.manager.stop_all();
        settle().await;
        let failed = (
            TransferStatus::Failed,
            Some("Interrupted by user".to_string()),
        );
        assert_eq!(t.statuses(), [failed.clone(), failed]);
    }

    #[tokio::test(start_paused = true)]
    async fn rename_with_the_suggested_existing_name_never_overwrites_the_target() {
        let t = setup(Opts {
            server: gated(),
            answers: vec![answer("rename", false, Some("a.txt"))],
            ..Opts::default()
        });
        std::fs::write(t.path("a.txt"), "old").unwrap();
        t.manager
            .enqueue_download(&[entry("a.txt")], "/", t.dir.path(), &t.site)
            .await;
        settle().await;
        t.host.server.release.notify_waiters();
        settle().await;
        let item = t.manager.all().remove(0);
        assert_eq!(item.local_path, t.path("a (1).txt").to_string_lossy());
        assert_eq!(item.status, TransferStatus::Finished);
        assert_eq!(std::fs::read_to_string(t.path("a.txt")).unwrap(), "old");
        assert_eq!(std::fs::read_to_string(t.path("a (1).txt")).unwrap(), "x");
    }

    #[tokio::test(start_paused = true)]
    async fn forgets_apply_to_all_once_the_batch_is_done() {
        let t = setup(Opts {
            server: gated(),
            answers: vec![answer("skip", true, None), answer("skip", false, None)],
            ..Opts::default()
        });
        std::fs::write(t.path("a.txt"), "old").unwrap();
        std::fs::write(t.path("b.txt"), "old").unwrap();
        t.manager
            .enqueue_download(&[entry("a.txt")], "/", t.dir.path(), &t.site)
            .await;
        settle().await;
        assert_eq!(t.prompts(), 1);
        t.manager
            .enqueue_download(&[entry("b.txt")], "/", t.dir.path(), &t.site)
            .await;
        settle().await;
        assert_eq!(t.prompts(), 2, "a later batch is asked again");
    }

    #[tokio::test(start_paused = true)]
    async fn does_not_follow_links_to_folders_in_a_remote_folder_download() {
        let server = gated();
        *server.list.lock().unwrap() = Some(Box::new(|p: &str| {
            if p == "/top" {
                vec![dir_entry("loop", true), entry("a.txt")]
            } else {
                Vec::new()
            }
        }));
        let t = setup(Opts {
            server,
            ..Opts::default()
        });
        t.manager
            .enqueue_download(&[dir_entry("top", false)], "/", t.dir.path(), &t.site)
            .await;
        assert_eq!(*t.host.server.listed.lock().unwrap(), ["/top"]);
        let remotes: Vec<String> = t.manager.all().into_iter().map(|i| i.remote_path).collect();
        assert_eq!(remotes, ["/top/a.txt"]);
    }

    #[tokio::test(start_paused = true)]
    async fn does_not_retry_errors_a_retry_cannot_fix() {
        let t = setup(Opts {
            connect_error: Some(SessionError::Permanent("530 Login incorrect.".into())),
            ..Opts::default()
        });
        t.manager
            .enqueue_download(&[entry("a.txt")], "/", t.dir.path(), &t.site)
            .await;
        settle().await;
        assert_eq!(t.connects(), 1);
        assert_eq!(
            t.statuses(),
            [(TransferStatus::Failed, Some("530 Login incorrect.".into()))]
        );
    }

    #[tokio::test(start_paused = true)]
    async fn waits_before_retrying_a_connection_failure() {
        let t = setup(Opts {
            connect_error: Some(SessionError::Transient("ECONNRESET".into())),
            settings: settings(1, 2),
            ..Opts::default()
        });
        t.manager
            .enqueue_download(&[entry("a.txt")], "/", t.dir.path(), &t.site)
            .await;
        settle().await;
        assert_eq!(t.connects(), 1, "the retry waits about a second");
        assert_eq!(t.manager.all()[0].status, TransferStatus::Queued);
        t.manager.stop_all();
    }

    #[tokio::test(start_paused = true)]
    async fn apply_to_all_also_answers_questions_already_waiting_from_other_workers() {
        let t = setup(Opts {
            server: gated(),
            answers: vec![answer("skip", true, None)],
            settings: settings(2, 2),
            ..Opts::default()
        });
        std::fs::write(t.path("a.txt"), "old").unwrap();
        std::fs::write(t.path("b.txt"), "old").unwrap();
        t.manager
            .enqueue_download(
                &[entry("a.txt"), entry("b.txt")],
                "/",
                t.dir.path(),
                &t.site,
            )
            .await;
        settle().await;
        assert_eq!(t.prompts(), 1);
        let skipped = (TransferStatus::Finished, Some("Skipped".to_string()));
        assert_eq!(t.statuses(), [skipped.clone(), skipped]);
    }

    #[tokio::test(start_paused = true)]
    async fn restores_unfinished_transfers_as_failed_ready_to_retry() {
        let dir = tempfile::tempdir().unwrap();
        QueueStore::open(dir.path()).save_now(&[TransferItem {
            id: "A".into(),
            site_id: "S".into(),
            direction: TransferDirection::Download,
            local_path: "/l".into(),
            remote_path: "/r".into(),
            size: Some(1),
            status: TransferStatus::Queued,
            transferred: 0,
            error: None,
            finished_at: None,
            speed: None,
        }]);
        let t = setup(Opts {
            dir: Some(dir),
            ..Opts::default()
        });
        assert!(t.manager.processing());
        assert_eq!(
            t.statuses(),
            [(
                TransferStatus::Failed,
                Some("Interrupted when RemoteSSH quit".into())
            )]
        );
    }

    // Review Focus 2 and the rest of the transfers.ts behaviour.

    #[tokio::test(start_paused = true)]
    async fn a_dropped_connection_resumes_the_items_own_partial_file() {
        let data: Vec<u8> = (0..1000u32).map(|i| (i * 7 % 251) as u8).collect();
        let server = Server::default();
        server
            .files
            .lock()
            .unwrap()
            .insert("/big.bin".into(), data.clone());
        server.fail_at_half.store(true, Ordering::SeqCst);
        let t = setup(Opts {
            server,
            settings: settings(1, 2),
            ..Opts::default()
        });
        t.manager
            .enqueue_download(&[sized("big.bin", 1000)], "/", t.dir.path(), &t.site)
            .await;
        settle().await;
        assert_eq!(t.manager.all()[0].status, TransferStatus::Queued);
        assert_eq!(std::fs::metadata(t.path("big.bin")).unwrap().len(), 500);
        tokio::time::sleep(Duration::from_millis(1100)).await;
        settle().await;
        assert_eq!(*t.host.server.offsets.lock().unwrap(), [0, 500]);
        assert_eq!(
            t.prompts(),
            0,
            "a retry continues its own file without asking"
        );
        let item = t.manager.all().remove(0);
        assert_eq!(item.status, TransferStatus::Finished);
        assert_eq!(item.transferred, 1000);
        assert_eq!(std::fs::read(t.path("big.bin")).unwrap(), data);
        assert!(t.host.sessions.lock().unwrap()[0].is_closed());
        assert_eq!(t.host.finished.lock().unwrap().len(), 1);
    }

    /// The server has all the bytes, but may have a gap before the last ones: only an upload that was cut off
    /// goes on, a file that was there before is left alone.
    #[tokio::test(start_paused = true)]
    async fn a_cut_off_upload_of_the_right_size_is_not_taken_for_complete() {
        for (transferred, offsets) in [(700, vec![1000]), (0, vec![])] {
            let dir = tempfile::tempdir().unwrap();
            let local = dir.path().join("a.bin");
            std::fs::write(&local, vec![1; 1000]).unwrap();
            QueueStore::open(dir.path()).save_now(&[TransferItem {
                id: "A".into(),
                site_id: "S".into(),
                direction: TransferDirection::Upload,
                local_path: local.to_string_lossy().into_owned(),
                remote_path: "/a.bin".into(),
                size: Some(1000),
                status: TransferStatus::Transferring,
                transferred,
                error: None,
                finished_at: None,
                speed: None,
            }]);
            let server = Server::default();
            let there = vec![0; 1000];
            server.files.lock().unwrap().insert("/a.bin".into(), there);
            let t = setup(Opts {
                server,
                dir: Some(dir),
                settings: Some(AppSettings {
                    default_overwrite_upload: OverwriteAction::Resume,
                    ..AppSettings::default()
                }),
                ..Opts::default()
            });
            t.manager.retry(&["A".into()]);
            settle().await;
            assert_eq!(t.manager.all()[0].status, TransferStatus::Finished);
            assert_eq!(*t.host.server.offsets.lock().unwrap(), offsets);
        }
    }

    #[tokio::test(start_paused = true)]
    async fn backs_off_1_2_4_seconds_then_gives_up() {
        let t = setup(Opts {
            connect_error: Some(SessionError::Transient("ECONNRESET".into())),
            settings: settings(1, 3),
            ..Opts::default()
        });
        let start = Instant::now();
        t.manager
            .enqueue_download(&[entry("a.txt")], "/", t.dir.path(), &t.site)
            .await;
        tokio::time::sleep(Duration::from_secs(10)).await;
        let at: Vec<u64> = t
            .host
            .connects
            .lock()
            .unwrap()
            .iter()
            .map(|i| (*i - start).as_millis() as u64 / 100)
            .collect();
        assert_eq!(at, [0, 10, 30, 70], "connects at 0, 1, 3 and 7 s");
        assert_eq!(
            *t.host.statuses.lock().unwrap(),
            [
                "Retrying a.txt in 1 s (1/3): ECONNRESET",
                "Retrying a.txt in 2 s (2/3): ECONNRESET",
                "Retrying a.txt in 4 s (3/3): ECONNRESET",
            ]
        );
        assert_eq!(
            t.statuses(),
            [(TransferStatus::Failed, Some("ECONNRESET".into()))]
        );
        assert_eq!(t.errors(), ["a.txt: ECONNRESET"]);
    }

    #[tokio::test(start_paused = true)]
    async fn a_failure_on_a_reused_connection_gets_one_free_retry_on_a_new_one() {
        let server = Server::default();
        server
            .files
            .lock()
            .unwrap()
            .insert("/a".into(), vec![1; 10]);
        server
            .files
            .lock()
            .unwrap()
            .insert("/b".into(), vec![2; 10]);
        let t = setup(Opts {
            server,
            settings: settings(1, 0),
            ..Opts::default()
        });
        t.manager
            .enqueue_download(&[sized("a", 10)], "/", t.dir.path(), &t.site)
            .await;
        settle().await;
        assert_eq!(t.connects(), 1);
        t.host.server.fail_at_half.store(true, Ordering::SeqCst);
        t.manager
            .enqueue_download(&[sized("b", 10)], "/", t.dir.path(), &t.site)
            .await;
        settle().await;
        assert_eq!(t.connects(), 2, "the pooled one failed, then a new one");
        assert!(t.host.statuses.lock().unwrap().is_empty(), "no backoff");
        let st: Vec<_> = t.statuses().into_iter().map(|s| s.0).collect();
        assert_eq!(st, [TransferStatus::Finished, TransferStatus::Finished]);
        assert_eq!(std::fs::read(t.path("b")).unwrap(), vec![2; 10]);
    }

    #[tokio::test(start_paused = true)]
    async fn pooled_connections_close_a_minute_after_the_queue_empties() {
        let server = Server::default();
        server.files.lock().unwrap().insert("/a".into(), vec![1; 4]);
        let t = setup(Opts {
            server,
            ..Opts::default()
        });
        t.manager
            .enqueue_download(&[sized("a", 4)], "/", t.dir.path(), &t.site)
            .await;
        settle().await;
        let session = t.host.sessions.lock().unwrap()[0].clone();
        tokio::time::sleep(Duration::from_secs(59)).await;
        assert!(!session.is_closed());
        tokio::time::sleep(Duration::from_secs(2)).await;
        assert!(session.is_closed());
        assert!(
            !t.host.browse.is_closed(),
            "the browse session is never closed"
        );
    }

    #[tokio::test(start_paused = true)]
    async fn close_idle_drops_pooled_connections_at_once() {
        let server = Server::default();
        server.files.lock().unwrap().insert("/a".into(), vec![1; 4]);
        let t = setup(Opts {
            server,
            ..Opts::default()
        });
        t.manager
            .enqueue_download(&[sized("a", 4)], "/", t.dir.path(), &t.site)
            .await;
        settle().await;
        t.manager.close_idle();
        settle().await;
        assert!(t.host.sessions.lock().unwrap()[0].is_closed());
    }

    #[tokio::test(start_paused = true)]
    async fn progress_is_published_at_most_ten_times_a_second_with_speed() {
        let server = Server {
            slow: true,
            ..Server::default()
        };
        server
            .files
            .lock()
            .unwrap()
            .insert("/a".into(), vec![0; 1000]);
        let t = setup(Opts {
            server,
            ..Opts::default()
        });
        t.manager
            .enqueue_download(&[sized("a", 1000)], "/", t.dir.path(), &t.site)
            .await;
        tokio::time::sleep(Duration::from_secs(2)).await;
        let published = t.host.published.lock().unwrap().clone();
        assert!(
            (8..=14).contains(&published.len()),
            "{} updates for 1000 progress calls",
            published.len()
        );
        for w in published.windows(2) {
            assert!(w[1].0 - w[0].0 >= Duration::from_millis(100));
        }
        let speeds: Vec<u64> = published
            .iter()
            .flat_map(|(_, u)| u.upserts.iter().filter_map(|i| i.speed))
            .collect();
        assert!(!speeds.is_empty());
        assert!(
            speeds.iter().all(|s| (900..=1100).contains(s)),
            "{speeds:?}"
        );
        let last = &published.last().unwrap().1;
        assert_eq!(last.upserts[0].status, TransferStatus::Finished);
        assert_eq!(last.upserts[0].speed, None);
        assert!(last.processing);
    }

    #[tokio::test(start_paused = true)]
    async fn the_queue_is_saved_two_seconds_after_a_change() {
        let t = setup(Opts {
            server: gated(),
            ..Opts::default()
        });
        let file = t.path("queue.json");
        t.manager
            .enqueue_download(&[entry("a.txt")], "/", &t.path("dl"), &t.site)
            .await;
        tokio::time::sleep(Duration::from_millis(1900)).await;
        assert!(!file.exists());
        tokio::time::sleep(Duration::from_millis(200)).await;
        assert_eq!(QueueStore::open(t.dir.path()).load().len(), 1);
        t.manager.stop_all();
        settle().await; // the running worker reports its cancellation
        t.manager.persist();
        let saved = QueueStore::open(t.dir.path()).load();
        assert_eq!(saved[0].error.as_deref(), Some("Interrupted by user"));
    }

    #[tokio::test(start_paused = true)]
    async fn upload_rename_never_overwrites_an_existing_remote_file() {
        let server = Server::default();
        server
            .files
            .lock()
            .unwrap()
            .insert("/up.txt".into(), b"server".to_vec());
        server
            .files
            .lock()
            .unwrap()
            .insert("/taken.txt".into(), b"keep".to_vec());
        let t = setup(Opts {
            server,
            answers: vec![
                answer("rename", false, Some("taken.txt")),
                answer("rename", false, Some("new.txt")),
            ],
            ..Opts::default()
        });
        std::fs::write(t.path("up.txt"), "local").unwrap();
        t.manager
            .enqueue_upload(&[t.path("up.txt")], "/", &t.site)
            .await;
        settle().await;
        assert_eq!(
            t.statuses(),
            [(
                TransferStatus::Failed,
                Some("/taken.txt already exists; choose another name.".into())
            )]
        );
        let id = t.manager.all()[0].id.clone();
        t.manager.retry(&[id]);
        settle().await;
        let item = t.manager.all().remove(0);
        assert_eq!(
            (item.status, item.remote_path.as_str()),
            (TransferStatus::Finished, "/new.txt")
        );
        let files = t.host.server.files.lock().unwrap();
        assert_eq!(files["/taken.txt"], b"keep");
        assert_eq!(files["/up.txt"], b"server");
        assert_eq!(files["/new.txt"], b"local");
    }

    #[tokio::test(start_paused = true)]
    async fn upload_expands_local_folders_in_name_order() {
        let t = setup(Opts::default());
        let top = t.path("top");
        std::fs::create_dir_all(top.join("sub")).unwrap();
        std::fs::write(top.join("b.txt"), "b").unwrap();
        std::fs::write(top.join("a.txt"), "a").unwrap();
        std::fs::write(top.join("sub/c.txt"), "c").unwrap();
        t.manager.set_processing(false);
        t.manager.enqueue_upload(&[top], "/srv", &t.site).await;
        let remotes: Vec<String> = t.manager.all().into_iter().map(|i| i.remote_path).collect();
        assert_eq!(
            remotes,
            ["/srv/top/a.txt", "/srv/top/b.txt", "/srv/top/sub/c.txt"]
        );
        let up = t.manager.all();
        assert!(up
            .iter()
            .all(|i| i.direction == TransferDirection::Upload && i.size == Some(1)));
    }

    #[tokio::test(start_paused = true)]
    async fn folder_downloads_stop_64_levels_deep() {
        let server = gated();
        *server.list.lock().unwrap() = Some(Box::new(|_: &str| vec![dir_entry("d", false)]));
        let t = setup(Opts {
            server,
            ..Opts::default()
        });
        t.manager
            .enqueue_download(&[dir_entry("top", false)], "/", t.dir.path(), &t.site)
            .await;
        assert_eq!(t.host.server.listed.lock().unwrap().len(), 64);
        assert!(
            t.errors()[0].contains("nested more than 64 levels deep"),
            "{:?}",
            t.errors()
        );
    }

    #[tokio::test(start_paused = true)]
    async fn retry_restarts_a_failed_item_and_clear_finished_drops_done_ones() {
        let t = setup(Opts {
            server: gated(),
            ..Opts::default()
        });
        t.manager
            .enqueue_download(
                &[entry("a.txt"), entry("b.txt")],
                "/",
                t.dir.path(),
                &t.site,
            )
            .await;
        settle().await;
        t.manager.stop_all();
        settle().await;
        let ids: Vec<String> = t.manager.all().into_iter().map(|i| i.id).collect();
        t.manager.set_processing(true);
        t.manager.retry(&ids[..1]);
        settle().await;
        assert_eq!(t.manager.all()[0].status, TransferStatus::Transferring);
        t.host.server.release.notify_waiters();
        settle().await;
        t.manager.clear_finished();
        tokio::time::sleep(Duration::from_millis(200)).await; // past the 100 ms publish
        let left: Vec<String> = t.manager.all().into_iter().map(|i| i.id).collect();
        assert_eq!(left, ids[1..]);
        let snap = t.manager.snapshot();
        assert_eq!(snap.upserts.len(), 1);
        assert!(snap.removed.is_empty());
        let removed: Vec<String> = t
            .host
            .published
            .lock()
            .unwrap()
            .iter()
            .flat_map(|(_, u)| u.removed.clone())
            .collect();
        assert_eq!(removed, ids[..1]);
    }

    #[tokio::test(start_paused = true)]
    async fn edited_uploads_skip_the_overwrite_question() {
        let server = Server::default();
        server
            .files
            .lock()
            .unwrap()
            .insert("/e.txt".into(), b"old".to_vec());
        let t = setup(Opts {
            server,
            ..Opts::default()
        });
        std::fs::write(t.path("e.txt"), "new").unwrap();
        t.manager
            .enqueue_edited_upload(&t.path("e.txt"), "/e.txt", &t.site);
        settle().await;
        assert_eq!(t.prompts(), 0);
        assert_eq!(t.host.server.files.lock().unwrap()["/e.txt"], b"new");
    }

    #[tokio::test(start_paused = true)]
    async fn stop_all_reaches_an_item_restarted_before_its_old_run_cleaned_up() {
        let server = gated();
        server.fail_permanent.store(true, Ordering::SeqCst);
        let t = setup(Opts {
            server,
            ..Opts::default()
        });
        let gate = Arc::new(tokio::sync::Semaphore::new(0));
        *t.manager.inner.tail_gate.lock().unwrap() = Some(gate.clone());
        t.manager
            .enqueue_download(&[entry("a.txt")], "/", t.dir.path(), &t.site)
            .await;
        settle().await;
        let item = t.manager.all().remove(0);
        assert_eq!(
            item.status,
            TransferStatus::Failed,
            "the first run failed and waits before its cleanup"
        );
        t.manager.retry(&[item.id]);
        settle().await;
        assert_eq!(t.manager.all()[0].status, TransferStatus::Transferring);
        gate.add_permits(1); // the old run cleans up now, after the restart
        settle().await;
        t.manager.stop_all();
        gate.add_permits(1);
        settle().await;
        assert_eq!(
            t.statuses(),
            [(TransferStatus::Failed, Some("Interrupted by user".into()))]
        );
    }

    #[tokio::test(start_paused = true)]
    async fn stop_all_while_a_failed_connection_closes_leaves_nothing_pending() {
        let server = Server {
            gate_close: true,
            ..Server::default()
        };
        server
            .files
            .lock()
            .unwrap()
            .insert("/a".into(), vec![1; 10]);
        server.fail_at_half.store(true, Ordering::SeqCst);
        let t = setup(Opts {
            server,
            settings: settings(1, 2),
            ..Opts::default()
        });
        t.manager
            .enqueue_download(&[sized("a", 10)], "/", t.dir.path(), &t.site)
            .await;
        settle().await;
        t.manager.stop_all();
        t.host.server.close_release.notify_waiters();
        settle().await;
        tokio::time::sleep(Duration::from_secs(5)).await;
        assert_eq!(
            t.statuses(),
            [(TransferStatus::Failed, Some("Interrupted by user".into()))]
        );
        assert_eq!(t.connects(), 1, "nothing was retried");
        assert!(!t.manager.processing());
    }

    /// A folder's setgid (or a program's setuid) must neither spread to everything below it nor be lost there.
    #[tokio::test]
    async fn recursive_chmod_keeps_each_items_own_special_bits() {
        let server = Arc::new(Server::default());
        *server.list.lock().unwrap() = Some(Box::new(|_| {
            ["-rw-r--r--", "-rwsr-xr-x"]
                .iter()
                .enumerate()
                .map(|(i, p)| FileEntry {
                    permissions: (*p).into(),
                    ..entry(&format!("f{i}"))
                })
                .collect()
        }));
        let s = Fake::new(&make_site(SiteFields::default()), &server);
        chmod_entries(&*s, "/w", &[dir_entry("site", false)], 0o2755, true)
            .await
            .unwrap();
        assert_eq!(
            *server.chmods.lock().unwrap(),
            [
                ("/w/site/f0".to_owned(), 0o755),
                ("/w/site/f1".to_owned(), 0o4755),
                ("/w/site".to_owned(), 0o2755),
            ]
        );
    }

    #[tokio::test]
    async fn recursive_chmod_changes_children_first_and_keeps_folders_openable() {
        let server = Arc::new(Server::default());
        *server.list.lock().unwrap() = Some(Box::new(|p: &str| match p {
            "/w/site" => vec![dir_entry("sub", false), entry("x"), dir_entry("ln", true)],
            "/w/site/sub" => vec![entry("y")],
            _ => Vec::new(),
        }));
        let site = make_site(SiteFields::default());
        let s = Fake::new(&site, &server);
        chmod_entries(
            &*s,
            "/w",
            &[dir_entry("site", false), entry("a")],
            0o644,
            true,
        )
        .await
        .unwrap();
        let expected: Vec<(String, u32)> = [
            ("/w/site/sub/y", 0o644),
            ("/w/site/sub", 0o755),
            ("/w/site/x", 0o644),
            ("/w/site/ln", 0o644),
            ("/w/site", 0o755),
            ("/w/a", 0o644),
        ]
        .iter()
        .map(|(p, m)| (p.to_string(), *m))
        .collect();
        assert_eq!(*server.chmods.lock().unwrap(), expected);
        server.chmods.lock().unwrap().clear();
        chmod_entries(&*s, "/w", &[dir_entry("site", false)], 0o600, false)
            .await
            .unwrap();
        assert_eq!(
            *server.chmods.lock().unwrap(),
            [("/w/site".to_string(), 0o600)]
        );
    }

    #[test]
    fn source_url_names_the_server() {
        let mut site = make_site(SiteFields {
            host: Some("files.example.com".into()),
            ..Default::default()
        });
        assert_eq!(source_url(&site), "sftp://files.example.com:22/");
        site.server_protocol = crate::types::ServerProtocol::Ftp;
        site.port = 2121;
        assert_eq!(source_url(&site), "ftp://files.example.com:2121/");
    }
}
