//! Events (docs/spec/actions.md 9): what the dispatcher emits after an action committed, so an app
//! can react to content changes without hooks in the database layer.
//!
//! The events are dispatched on the framework's event bus ("Framework assumptions to verify" #11
//! holds): an app receives one with a listener on its type,
//! `events.listen(|event: laravel::event::Event<LeafUpdated>| async move { … })`. The test kit
//! sees every event first, through Oxleaf's own observers, whatever its type.

use std::any::Any;
use std::future::Future;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};

use chrono::{DateTime, Utc};
use serde_json::{Map, Value};

use super::error::time_text;
use super::{Actor, Principal, Source};

/// An event (actions.md 9.1). Each one is a public struct in [`oxleaf::action::events`](super::events)
/// with a public `meta` and one public field per payload member.
pub trait Event: BusEvent + Send + Sync + 'static {
    /// The event's name: `"LeafPublished"`.
    fn name(&self) -> &'static str;
    /// Who, through which source and when.
    fn meta(&self) -> &EventMeta;
    /// The flat JSON form of 9.2: `event`, the members of [`EventMeta`], then the payload.
    fn to_json(&self) -> Value;
}

/// What every event carries (actions.md 9.1).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EventMeta {
    /// The struct name of the action or system operation.
    pub action: &'static str,
    pub actor: Actor,
    pub source: Source,
    /// The dispatch's now.
    pub at: DateTime<Utc>,
}

impl EventMeta {
    /// The meta of an event of the action named `action` (its struct name), dispatched by
    /// `principal` at `at` (the dispatch's now, `ActionCx::now`).
    #[must_use]
    pub fn new(action: &'static str, principal: &Principal, at: DateTime<Utc>) -> EventMeta {
        EventMeta {
            action,
            actor: *principal.actor(),
            source: principal.source(),
            at,
        }
    }

    /// The JSON form of an event named `event` (9.2): `event`, `action`, `actor` (the bare form of
    /// 2.2), `source` and `at`, then the members of `payload`, a JSON object.
    #[must_use]
    pub fn json(&self, event: &str, payload: Value) -> Value {
        let mut out = Map::new();
        out.insert("event".to_owned(), Value::from(event));
        out.insert("action".to_owned(), Value::from(self.action));
        out.insert(
            "actor".to_owned(),
            serde_json::to_value(self.actor).unwrap_or(Value::Null),
        );
        out.insert("source".to_owned(), Value::from(self.source.wire()));
        out.insert("at".to_owned(), Value::from(time_text(self.at)));
        if let Value::Object(payload) = payload {
            out.extend(payload);
        }
        Value::Object(out)
    }
}

/// The delivery of an event on the framework's event bus.
type Delivery = Pin<Box<dyn Future<Output = laravel::Result<()>> + Send>>;

/// What lets the dispatcher hand a boxed event to the framework's bus by its own type, so a
/// listener on that type receives it. Every `Send + Sync + 'static` type has it; an event
/// implements nothing for it.
#[doc(hidden)]
pub trait BusEvent {
    fn into_bus(self: Box<Self>) -> Delivery;
}

impl<T: Send + Sync + 'static> BusEvent for T {
    fn into_bus(self: Box<Self>) -> Delivery {
        Box::pin(laravel::event::dispatch(*self))
    }
}

/// A function that sees every emitted event: the test kit's capture and its listeners.
pub(crate) type Observer = Arc<dyn Fn(&dyn Event) + Send + Sync>;

/// Emits the events of a committed dispatch (9.1): in the outcome's order, each to every observer
/// and then on the framework's bus (inside the app's context). A listener or observer that fails
/// or panics is logged at `error` level and changes nothing: not the dispatch's result, not the
/// next event.
#[derive(Default)]
pub(crate) struct Emitter {
    observers: Vec<Observer>,
}

impl std::fmt::Debug for Emitter {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Emitter")
            .field("observers", &self.observers.len())
            .finish()
    }
}

impl Emitter {
    pub(crate) fn new(observers: Vec<Observer>) -> Emitter {
        Emitter { observers }
    }

    /// Emits `events` in order.
    pub(crate) async fn emit(&self, events: Vec<Box<dyn Event>>) {
        let bus = laravel::context::Context::current().is_some();
        for event in events {
            for observer in &self.observers {
                if let Err(panic) = catch_unwind(AssertUnwindSafe(|| observer(&*event))) {
                    laravel::report(laravel::Error::msg(format!(
                        "oxleaf: an observer of {} panicked: {}",
                        event.name(),
                        panic_text(panic.as_ref())
                    )));
                }
            }
            if bus {
                publish(event).await;
            }
        }
    }
}

/// Dispatches one event on the framework's bus by its own type. The bus stops at the first
/// listener of the event that fails; its error or panic is logged.
async fn publish(event: Box<dyn Event>) {
    let name = event.name();
    match CatchUnwind(event.into_bus()).await {
        Ok(Ok(())) => {}
        Ok(Err(error)) => laravel::report(laravel::Error::msg(format!(
            "oxleaf: a listener of {name} failed: {error:#}"
        ))),
        Err(panic) => laravel::report(laravel::Error::msg(format!(
            "oxleaf: a listener of {name} panicked: {}",
            panic_text(panic.as_ref())
        ))),
    }
}

/// The message of a panic payload.
fn panic_text(panic: &(dyn Any + Send)) -> &str {
    panic
        .downcast_ref::<&str>()
        .copied()
        .or_else(|| panic.downcast_ref::<String>().map(String::as_str))
        .unwrap_or("a panic without a message")
}

/// A delivery that turns a panic while it is polled into an `Err`.
struct CatchUnwind(Delivery);

impl Future for CatchUnwind {
    type Output = Result<laravel::Result<()>, Box<dyn Any + Send>>;

    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        let delivery = self.0.as_mut();
        match catch_unwind(AssertUnwindSafe(|| delivery.poll(cx))) {
            Ok(Poll::Pending) => Poll::Pending,
            Ok(Poll::Ready(output)) => Poll::Ready(Ok(output)),
            Err(panic) => Poll::Ready(Err(panic)),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicU32, Ordering};

    use serde_json::json;

    use super::*;
    use crate::id::{LeafId, UserId};

    crate::action::events::event! {
        /// A test event.
        Poked {
            leaf: LeafId,
            count: u32,
        }
    }

    fn poked() -> Poked {
        let user: UserId = "0b7c0000-0000-4000-8000-000000000001"
            .parse()
            .expect("an id");
        Poked {
            meta: EventMeta::new(
                "PokeLeaf",
                &Principal::admin(user),
                "2026-12-01T12:00:00Z".parse().expect("a time"),
            ),
            leaf: "5d3f6a1e-0c4b-4d55-9b7e-0f6a2c1d9e10"
                .parse()
                .expect("an id"),
            count: 2,
        }
    }

    #[test]
    fn the_json_form_is_flat_with_the_meta_first() {
        let json = poked().to_json();

        assert_eq!(
            json,
            json!({
                "event": "Poked",
                "action": "PokeLeaf",
                "actor": { "kind": "user", "user": "0b7c0000-0000-4000-8000-000000000001" },
                "source": "admin",
                "at": "2026-12-01T12:00:00Z",
                "leaf": "5d3f6a1e-0c4b-4d55-9b7e-0f6a2c1d9e10",
                "count": 2
            })
        );
        let keys: Vec<&str> = json
            .as_object()
            .expect("an object")
            .keys()
            .map(String::as_str)
            .collect();
        assert_eq!(
            keys,
            ["event", "action", "actor", "source", "at", "leaf", "count"]
        );
    }

    #[laravel::test]
    async fn an_event_reaches_the_listeners_of_its_type_and_a_failing_one_changes_nothing() {
        let seen = Arc::new(AtomicU32::new(0));
        let counted = Arc::clone(&seen);
        let app = laravel::Application::configure()
            .for_testing(env!("CARGO_MANIFEST_DIR"))
            .with_events(move |events, _| {
                let counted = Arc::clone(&counted);
                events.listen(move |event: laravel::event::Event<Poked>| {
                    let counted = Arc::clone(&counted);
                    async move {
                        counted.fetch_add(event.count, Ordering::SeqCst);
                    }
                });
                events.listen(|_: laravel::event::Event<Poked>| async {
                    Err::<(), _>(laravel::Error::msg("the second listener fails"))
                });
            })
            .create();

        app.scope(async || {
            Emitter::default()
                .emit(vec![Box::new(poked()), Box::new(poked())])
                .await;
        })
        .await;

        // Both events reached the listener of their type; the failing listener after it was
        // logged and stopped neither the emission nor the next event.
        assert_eq!(seen.load(Ordering::SeqCst), 4);
    }

    #[laravel::test]
    async fn a_panicking_observer_changes_nothing_for_the_next_event_or_observer() {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let recorded = Arc::clone(&seen);
        let emitter = Emitter::new(vec![
            Arc::new(|event: &dyn Event| {
                assert_ne!(event.name(), "Poked", "the first observer panics");
            }),
            Arc::new(move |event: &dyn Event| {
                recorded
                    .lock()
                    .expect("not poisoned")
                    .push(event.to_json()["count"].clone());
            }),
        ]);

        emitter
            .emit(vec![Box::new(poked()), Box::new(poked())])
            .await;

        assert_eq!(*seen.lock().expect("not poisoned"), [json!(2), json!(2)]);
    }
}
