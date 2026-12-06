//! The action registry (docs/spec/actions.md 3.2): every write action with its input and output
//! schema, built once at boot by `OxleafServiceProvider` and immutable afterwards.

use std::future::Future;
use std::pin::Pin;
use std::str::FromStr;

use serde_json::Value;

use super::dispatcher::Prelude;
use super::{Action, ActionMeta, Dispatcher, Error, Principal, decode, schema};
use crate::audit::AuditCode;

/// A boxed future that may move between threads.
pub(crate) type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// How the dynamic path runs one entry: decode the JSON input into the action's struct, run the
/// pipeline from step 3, encode the output.
type RunAction = for<'a> fn(
    &'a Dispatcher,
    &'a Principal,
    Value,
    &'a [String],
    Prelude,
) -> BoxFuture<'a, Result<Value, Error>>;

/// One action of the registry (3.2).
pub struct ActionEntry {
    pub meta: ActionMeta,
    /// JSON Schema 2020-12 of the input struct (section 5).
    pub input_schema: Value,
    /// JSON Schema 2020-12 of `Action::Output`.
    pub output_schema: Value,
    run: RunAction,
    /// The optional input fields that never take `null` (5.1).
    non_nullable: Vec<String>,
    /// Registers the entry's generated command (11.2).
    command: crate::cli::Register,
}

impl std::fmt::Debug for ActionEntry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ActionEntry")
            .field("meta", &self.meta)
            .field("input_schema", &self.input_schema)
            .field("output_schema", &self.output_schema)
            .finish_non_exhaustive()
    }
}

impl ActionEntry {
    /// The entry of `A`, its schemas generated now.
    ///
    /// # Errors
    ///
    /// A sentence when the input struct does not fit section 5 (it accepts unknown keys or is no
    /// object).
    pub(crate) fn of<A: Action>() -> Result<ActionEntry, String> {
        let input = schema::input_schema::<A>(A::META.name, A::META.description)?;
        Ok(ActionEntry {
            meta: A::META,
            input_schema: input.schema,
            output_schema: schema::output_schema::<A::Output>(),
            run: run::<A>,
            non_nullable: input.non_nullable,
            command: crate::cli::action_command::<A>,
        })
    }

    /// The hook that registers the entry's generated command (actions.md 11.2).
    pub(crate) fn command(&self) -> crate::cli::Register {
        self.command
    }

    /// Runs the entry with a JSON input: decode (3.4 step 2), then the pipeline from step 3 with
    /// what the dispatch did before it authenticated the principal.
    pub(crate) fn run<'a>(
        &'a self,
        dispatcher: &'a Dispatcher,
        principal: &'a Principal,
        input: Value,
        prelude: Prelude,
    ) -> BoxFuture<'a, Result<Value, Error>> {
        (self.run)(dispatcher, principal, input, &self.non_nullable, prelude)
    }
}

fn run<'a, A: Action>(
    dispatcher: &'a Dispatcher,
    principal: &'a Principal,
    input: Value,
    non_nullable: &'a [String],
    prelude: Prelude,
) -> BoxFuture<'a, Result<Value, Error>> {
    Box::pin(async move {
        let action: A = decode::decode(A::META.wire_name, input, non_nullable)?;
        let output = dispatcher
            .pipeline(principal, action, Some(prelude))
            .await?;
        serde_json::to_value(output).map_err(|error| {
            Error::new(
                super::ErrorKind::Internal,
                format!("the output of {} does not serialize: {error}", A::META.name),
                super::ErrorData::None,
            )
        })
    })
}

/// Every write action of the app (3.2), sorted by wire name in byte order.
#[derive(Debug)]
pub struct ActionRegistry {
    entries: Vec<ActionEntry>,
}

impl ActionRegistry {
    /// Every entry, sorted by `wire_name`, byte order.
    #[must_use]
    pub fn all(&self) -> &[ActionEntry] {
        &self.entries
    }

    /// The entry with this wire name.
    #[must_use]
    pub fn get(&self, wire_name: &str) -> Option<&ActionEntry> {
        self.entries
            .binary_search_by(|entry| entry.meta.wire_name.cmp(wire_name))
            .ok()
            .map(|index| &self.entries[index])
    }

    /// The entry with this struct name.
    #[must_use]
    pub fn by_name(&self, name: &str) -> Option<&ActionEntry> {
        self.entries.iter().find(|entry| entry.meta.name == name)
    }

    /// The registry of these entries, in registration order (Oxleaf's own, then the ones
    /// `Oxleaf::action` registered).
    ///
    /// # Errors
    ///
    /// The first problem, as the boot error's text after `oxleaf: `: an entry whose schema could
    /// not be built; `duplicate action wire name: <wire_name>` when two actions share a struct
    /// name or a wire name (naming the later one's wire name); a wire name that does not follow
    /// the struct name (3.1); an audit code that is none of the 30.
    pub(crate) fn build(
        entries: impl IntoIterator<Item = Result<ActionEntry, String>>,
    ) -> Result<ActionRegistry, String> {
        let mut built: Vec<ActionEntry> = Vec::new();
        for entry in entries {
            let entry = entry?;
            let meta = &entry.meta;
            if built
                .iter()
                .any(|other| other.meta.name == meta.name || other.meta.wire_name == meta.wire_name)
            {
                return Err(format!("duplicate action wire name: {}", meta.wire_name));
            }
            match expected_wire_name(meta.name) {
                Some(expected) if expected == meta.wire_name => {}
                expected => {
                    return Err(format!(
                        "the wire name of action {} is {}, but its struct name gives {}",
                        meta.name,
                        meta.wire_name,
                        expected
                            .as_deref()
                            .unwrap_or("none (it needs a verb and a resource)"),
                    ));
                }
            }
            if AuditCode::from_str(meta.audit_code).is_err() {
                return Err(format!(
                    "action {} has the audit code {}, which is none of the 30 audit codes",
                    meta.name, meta.audit_code
                ));
            }
            built.push(entry);
        }
        built.sort_by(|a, b| a.meta.wire_name.cmp(b.meta.wire_name));
        Ok(ActionRegistry { entries: built })
    }
}

/// The wire name a struct name gives (3.1): `<Verb><Resource>` becomes the resource in snake
/// case, `_`, the verb in lower case (`RestoreRevision` gives `revision_restore`). `None` for a
/// name that is not two or more Pascal-case words.
fn expected_wire_name(name: &str) -> Option<String> {
    let mut words: Vec<String> = Vec::new();
    for char in name.chars() {
        if char.is_ascii_uppercase() {
            words.push(char.to_ascii_lowercase().to_string());
        } else if char.is_ascii_lowercase() || char.is_ascii_digit() {
            words.last_mut()?.push(char);
        } else {
            return None;
        }
    }
    let (verb, resource) = words.split_first()?;
    if resource.is_empty() {
        return None;
    }
    Some(format!("{}_{verb}", resource.join("_")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_wire_name_is_the_resource_then_the_verb() {
        let cases = [
            ("UpdateLeaf", Some("leaf_update")),
            ("RestoreRevision", Some("revision_restore")),
            ("ResendInvitation", Some("invitation_resend")),
            ("EmptyTrash", Some("trash_empty")),
            ("ChangePassword", Some("password_change")),
            ("TouchNote", Some("note_touch")),
            ("ClashFlag", Some("flag_clash")),
            ("Update", None),
            ("updateLeaf", None),
            ("Update_Leaf", None),
            ("", None),
        ];

        for (name, wire_name) in cases {
            assert_eq!(expected_wire_name(name).as_deref(), wire_name, "{name}");
        }
    }
}
