//! Routes engine questions to the renderer and the answers back.

use crate::engine::session::Prompter;
use crate::types::{PromptEnvelope, PromptRequest};
use async_trait::async_trait;
use serde_json::Value;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use tokio::sync::oneshot;

type Emitter = Box<dyn Fn(PromptEnvelope) + Send + Sync>;
type Dismiss = Box<dyn Fn(u64) + Send + Sync>;

/// Sends each prompt out as an `event:prompt` envelope (through the emitter the app wires in)
/// and waits for `answer`. Dismissed prompts resolve with `null`. A question nobody waits for any more
/// (its connect was cancelled) is reported through `dismiss`, so the window takes it away.
pub struct PromptBroker {
    emit: Emitter,
    dismiss: Dismiss,
    next_id: AtomicU64,
    pending: Mutex<HashMap<u64, oneshot::Sender<Value>>>,
}

impl PromptBroker {
    pub fn new(
        emit: impl Fn(PromptEnvelope) + Send + Sync + 'static,
        dismiss: impl Fn(u64) + Send + Sync + 'static,
    ) -> Self {
        Self {
            emit: Box::new(emit),
            dismiss: Box::new(dismiss),
            next_id: AtomicU64::new(1),
            pending: Mutex::new(HashMap::new()),
        }
    }

    /// Resolves an open prompt; an unknown or already answered id is ignored.
    pub fn answer(&self, id: u64, value: Value) {
        if let Some(tx) = self.pending.lock().unwrap().remove(&id) {
            let _ = tx.send(value);
        }
    }

    /// Resolves every open prompt with `null` (disconnect, quit).
    pub fn cancel_all(&self) {
        let open: Vec<_> = self.pending.lock().unwrap().drain().collect();
        for (_, tx) in open {
            let _ = tx.send(Value::Null);
        }
    }
}

/// Takes the question away when its asker is dropped before the answer.
struct Asking<'a> {
    broker: &'a PromptBroker,
    id: u64,
}

impl Drop for Asking<'_> {
    fn drop(&mut self) {
        let open = self.broker.pending.lock().unwrap().remove(&self.id);
        if open.is_some() {
            (self.broker.dismiss)(self.id);
        }
    }
}

#[async_trait]
impl Prompter for PromptBroker {
    async fn ask(&self, request: PromptRequest) -> Value {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = oneshot::channel();
        self.pending.lock().unwrap().insert(id, tx);
        let _asking = Asking { broker: self, id };
        (self.emit)(PromptEnvelope { id, request });
        rx.await.unwrap_or(Value::Null)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::sync::Arc;

    fn req() -> PromptRequest {
        PromptRequest::Password {
            title: "t".into(),
            message: "m".into(),
        }
    }

    fn broker() -> (Arc<PromptBroker>, Arc<Mutex<Vec<PromptEnvelope>>>) {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let sink = seen.clone();
        let b = Arc::new(PromptBroker::new(
            move |e| sink.lock().unwrap().push(e),
            |_| {},
        ));
        (b, seen)
    }

    async fn first_id(seen: &Mutex<Vec<PromptEnvelope>>) -> u64 {
        loop {
            if let Some(e) = seen.lock().unwrap().first() {
                return e.id;
            }
            tokio::task::yield_now().await;
        }
    }

    #[tokio::test]
    async fn round_trip() {
        let (b, seen) = broker();
        let b2 = b.clone();
        let task = tokio::spawn(async move { b2.ask(req()).await });
        let id = first_id(&seen).await;
        assert_eq!(seen.lock().unwrap()[0].request, req());
        b.answer(id, json!("secret"));
        assert_eq!(task.await.unwrap(), json!("secret"));
        b.answer(id, json!("again")); // unknown id: ignored
    }

    #[tokio::test]
    async fn ids_are_unique() {
        let (b, seen) = broker();
        let (b1, b2) = (b.clone(), b.clone());
        let t1 = tokio::spawn(async move { b1.ask(req()).await });
        let t2 = tokio::spawn(async move { b2.ask(req()).await });
        while seen.lock().unwrap().len() < 2 {
            tokio::task::yield_now().await;
        }
        let ids: Vec<u64> = seen.lock().unwrap().iter().map(|e| e.id).collect();
        assert_ne!(ids[0], ids[1]);
        b.cancel_all();
        t1.await.unwrap();
        t2.await.unwrap();
    }

    #[tokio::test]
    async fn cancel_all_resolves_with_null() {
        let (b, seen) = broker();
        let b2 = b.clone();
        let task = tokio::spawn(async move { b2.ask(req()).await });
        first_id(&seen).await;
        b.cancel_all();
        assert_eq!(task.await.unwrap(), Value::Null);
    }
}
