//! The events the test kit captures (docs/spec/harness.md 4.3, `TestApp::events`).

use serde_json::Value;

use crate::action::{ContentEvent, EventMeta};

/// One emitted event as the kit captured it at emission: its name, its meta and its JSON form
/// (docs/spec/actions.md 9.2). It implements [`ContentEvent`], so a test reads it as it would read
/// the event itself: `app.events()[0].to_json()`.
#[derive(Clone, Debug, PartialEq)]
pub struct CapturedEvent {
    name: &'static str,
    meta: EventMeta,
    json: Value,
}

impl CapturedEvent {
    /// The capture of `event`.
    pub(crate) fn of(event: &dyn ContentEvent) -> CapturedEvent {
        CapturedEvent {
            name: event.name(),
            meta: event.meta().clone(),
            json: event.to_json(),
        }
    }
}

impl ContentEvent for CapturedEvent {
    fn name(&self) -> &'static str {
        self.name
    }

    fn meta(&self) -> &EventMeta {
        &self.meta
    }

    fn to_json(&self) -> Value {
        self.json.clone()
    }
}
