//! Extensions: crates (or modules of the app) that add actions, reads, capabilities, audit codes,
//! audit target kinds, message keys, admin resources and leaf slots, compiled into the site and
//! registered in its `configure` with `ox.extension::<E>()`.

use std::any::TypeId;

use super::registry::{audit_code_problem, wire_name_problem};
use super::{Action, ActionEntry, ActionMeta, Read, ReadEntry, ReadMeta};
use crate::admin::resource::{LeafSlot, Resource};
use crate::audit::TargetKind;
use crate::auth::ExtensionCapability;
use crate::schema::Label;

/// An extension: a namespace and what it registers under it.
///
/// ```ignore
/// pub struct Shop;
///
/// impl Extension for Shop {
///     const NAMESPACE: &'static str = "shop";
///     const VERSION: &'static str = env!("CARGO_PKG_VERSION");
///
///     fn label() -> Label {
///         Label::new("Shop").with("nl", "Winkel")
///     }
///
///     fn register(ext: &mut ExtensionBuilder) {
///         ext.table("shop_variants")
///             .capability(MANAGE, Label::new("Manage variants").with("nl", "Varianten beheren"))
///             .audit_code("shop.variant_created", Label::new("Created a variant").with("nl", "Variant gemaakt"))
///             .action::<CreateVariant>();
///     }
/// }
/// ```
///
/// Every key it registers carries its namespace: action wire names and read names start with
/// `<namespace>_`, capabilities, audit codes, target kinds and message keys with `<namespace>.`,
/// tables with `<namespace>_`. The boot checks the namespace and every key.
pub trait Extension: 'static {
    /// The namespace that prefixes every key the extension registers: one lowercase word of 2 to
    /// 24 letters and digits that starts with a letter.
    const NAMESPACE: &'static str;
    /// The extension's crate version: `env!("CARGO_PKG_VERSION")` in the extension's crate.
    const VERSION: &'static str;
    /// The extension's name in the admin, in English and Dutch.
    fn label() -> Label;
    /// Registers what the extension adds.
    fn register(ext: &mut ExtensionBuilder);
}

/// How the registry entry of an action or read is built: its schemas are generated then.
type EntryOf<T> = fn() -> Result<T, String>;

/// What an extension registers, in its `register`.
#[derive(Clone, Debug)]
pub struct ExtensionBuilder {
    namespace: &'static str,
    actions: Vec<(ActionMeta, EntryOf<ActionEntry>)>,
    reads: Vec<(ReadMeta, EntryOf<ReadEntry>)>,
    messages: Vec<(&'static str, Label)>,
    capabilities: Vec<(ExtensionCapability, Label)>,
    audit_codes: Vec<(&'static str, Label)>,
    target_kinds: Vec<(TargetKind, Label)>,
    resources: Vec<Resource>,
    slots: Vec<LeafSlot>,
    tables: Vec<&'static str>,
}

impl ExtensionBuilder {
    fn new(namespace: &'static str) -> ExtensionBuilder {
        ExtensionBuilder {
            namespace,
            actions: Vec::new(),
            reads: Vec::new(),
            messages: Vec::new(),
            capabilities: Vec::new(),
            audit_codes: Vec::new(),
            target_kinds: Vec::new(),
            resources: Vec::new(),
            slots: Vec::new(),
            tables: Vec::new(),
        }
    }

    /// The extension's namespace.
    #[must_use]
    pub fn namespace(&self) -> &'static str {
        self.namespace
    }

    /// An action of the extension. Its wire name is the namespace, `_`, and the wire name its
    /// struct name gives (`UpdateVariant` of `shop`: `shop_variant_update`); its audit code is a
    /// core code or one the extension registers.
    pub fn action<A: Action>(&mut self) -> &mut Self {
        self.actions.push((A::META, ActionEntry::of::<A>));
        self
    }

    /// A read of the extension. Its name starts with the namespace and `_`.
    pub fn read<R: Read>(&mut self) -> &mut Self {
        self.reads.push((R::META, ReadEntry::of::<R>));
        self
    }

    /// A message key the extension's actions use in their problems (`shop.sku.taken`), with its
    /// text.
    pub fn message(&mut self, key: &'static str, text: impl Into<Label>) -> &mut Self {
        self.messages.push((key, text.into()));
        self
    }

    /// A capability that roles can hold and agent tokens can carry (`shop.variants.manage`), with
    /// its label. Once per key.
    pub fn capability(
        &mut self,
        capability: ExtensionCapability,
        label: impl Into<Label>,
    ) -> &mut Self {
        self.capabilities.push((capability, label.into()));
        self
    }

    /// An audit code of the extension's actions (`shop.variant_created`), with its label.
    pub fn audit_code(&mut self, code: &'static str, label: impl Into<Label>) -> &mut Self {
        self.audit_codes.push((code, label.into()));
        self
    }

    /// An audit target kind of the extension's actions (`TargetKind::extension("shop.variant")`),
    /// with its label.
    pub fn target_kind(&mut self, kind: TargetKind, label: impl Into<Label>) -> &mut Self {
        self.target_kinds.push((kind, label.into()));
        self
    }

    /// An admin resource of the extension.
    pub fn resource(&mut self, resource: Resource) -> &mut Self {
        self.resources.push(resource);
        self
    }

    /// A leaf slot of the extension.
    pub fn leaf_slot(&mut self, slot: LeafSlot) -> &mut Self {
        self.slots.push(slot);
        self
    }

    /// A table of the extension's own (`shop_variants`), created by a framework migration of its
    /// service provider and written only inside the `execute` of its own actions.
    pub fn table(&mut self, name: &'static str) -> &mut Self {
        self.tables.push(name);
        self
    }
}

/// An extension as `Oxleaf::extension` registered it.
#[derive(Clone, Debug)]
pub(crate) struct RegisteredExtension {
    type_id: TypeId,
    label: Label,
    version: &'static str,
    builder: ExtensionBuilder,
}

impl RegisteredExtension {
    /// The registration of `E`: what its `register` adds.
    pub(crate) fn of<E: Extension>() -> RegisteredExtension {
        let mut builder = ExtensionBuilder::new(E::NAMESPACE);
        E::register(&mut builder);
        RegisteredExtension {
            type_id: TypeId::of::<E>(),
            label: E::label(),
            version: E::VERSION,
            builder,
        }
    }

    /// Whether this is the registration of the same Rust type.
    pub(crate) fn same_type(&self, other: &RegisteredExtension) -> bool {
        self.type_id == other.type_id
    }

    /// The entries of the extension's actions, each with the namespace.
    pub(crate) fn action_entries(&self) -> impl Iterator<Item = Result<ActionEntry, String>> + '_ {
        self.builder.actions.iter().map(|(_, entry)| {
            entry().map(|mut entry| {
                entry.namespace = Some(self.builder.namespace);
                entry
            })
        })
    }

    /// The entries of the extension's reads, each with the namespace.
    pub(crate) fn read_entries(&self) -> impl Iterator<Item = Result<ReadEntry, String>> + '_ {
        self.builder.reads.iter().map(|(_, entry)| {
            entry().map(|mut entry| {
                entry.namespace = Some(self.builder.namespace);
                entry
            })
        })
    }
}

/// The namespaces no extension may take: Oxleaf's own words, the first path segments of the admin,
/// the resource words of Oxleaf's wire names and the capability prefixes.
const RESERVED: &[&str] = &[
    "oxleaf",
    "core",
    "admin",
    "api",
    "test",
    "login",
    "sites",
    "assets",
    "trash",
    "users",
    "roles",
    "audit",
    "account",
    "invitation",
    "leaf",
    "revision",
    "asset",
    "folder",
    "redirect",
    "user",
    "password",
    "token",
    "schema",
    "tree",
    "move",
    "upload",
    "role",
    "session",
    "presence",
    "preview",
    "refs",
    "ref",
    "redirects",
    "tokens",
];

/// Whether a text has the form of a namespace: one lowercase word of 2 to 24 letters and digits
/// that starts with a letter.
pub(crate) fn is_namespace_form(text: &str) -> bool {
    let bytes = text.as_bytes();
    (2..=24).contains(&bytes.len())
        && bytes[0].is_ascii_lowercase()
        && bytes
            .iter()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit())
}

/// Whether a text is one segment of a key: lowercase letters, digits and `_`, starting with a
/// letter.
pub(crate) fn is_key_segment(text: &str) -> bool {
    let mut bytes = text.bytes();
    bytes.next().is_some_and(|byte| byte.is_ascii_lowercase())
        && bytes.all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_')
}

/// Whether a text is one segment of a message key: like a key segment, with upper-case letters
/// after the first (`sku.alreadyTaken`), as the core message keys have them.
fn is_message_segment(text: &str) -> bool {
    let mut bytes = text.bytes();
    bytes.next().is_some_and(|byte| byte.is_ascii_lowercase())
        && bytes.all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
}

/// Whether a text is lowercase kebab-case: words of lowercase letters and digits joined by `-`,
/// starting with a letter.
fn is_kebab(text: &str) -> bool {
    text.as_bytes().first().is_some_and(u8::is_ascii_lowercase)
        && text.split('-').all(|word| {
            !word.is_empty()
                && word
                    .bytes()
                    .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit())
        })
}

/// The rest of `key` after `<namespace><separator>`, when it starts with them.
fn below<'k>(key: &'k str, namespace: &str, separator: char) -> Option<&'k str> {
    key.strip_prefix(namespace)?.strip_prefix(separator)
}

/// `<namespace>.<segment>[.<segment>…]`.
fn is_dotted(key: &str, namespace: &str, segment: fn(&str) -> bool) -> bool {
    below(key, namespace, '.').is_some_and(|rest| rest.split('.').all(segment))
}

/// `<namespace>.<name>` with one segment.
fn is_single(key: &str, namespace: &str) -> bool {
    below(key, namespace, '.').is_some_and(is_key_segment)
}

/// What one registered extension registers, after the boot checked it.
#[derive(Debug)]
pub(crate) struct ExtensionInfo {
    pub(crate) namespace: &'static str,
    pub(crate) label: Label,
    pub(crate) version: &'static str,
    pub(crate) actions: Vec<ActionMeta>,
    pub(crate) reads: Vec<ReadMeta>,
    pub(crate) messages: Vec<(&'static str, Label)>,
    pub(crate) capabilities: Vec<(ExtensionCapability, Label)>,
    pub(crate) audit_codes: Vec<(&'static str, Label)>,
    pub(crate) target_kinds: Vec<(TargetKind, Label)>,
    pub(crate) resources: Vec<Resource>,
    pub(crate) slots: Vec<LeafSlot>,
    pub(crate) tables: Vec<&'static str>,
}

/// The registered extensions of an app, in registration order: built and checked once at boot, an
/// instance of the app's container.
#[derive(Debug, Default)]
pub(crate) struct Extensions {
    items: Vec<ExtensionInfo>,
}

impl Extensions {
    /// The extensions, checked: the first problem, in the order of the boot checks, as the boot
    /// error's text after `oxleaf: `.
    ///
    /// # Errors
    ///
    /// An invalid, reserved or duplicate namespace; an action wire name that does not follow the
    /// struct name and the namespace; a read name without the namespace; an action audit code that
    /// is neither a core code nor one the extension registers; a key of the wrong form; a key
    /// registered twice.
    pub(crate) fn build(registered: &[RegisteredExtension]) -> Result<Extensions, String> {
        let builders: Vec<&ExtensionBuilder> = registered.iter().map(|r| &r.builder).collect();
        for builder in &builders {
            if !is_namespace_form(builder.namespace) {
                return Err(format!(
                    "invalid extension namespace: {}",
                    builder.namespace
                ));
            }
        }
        for builder in &builders {
            if RESERVED.contains(&builder.namespace) {
                return Err(format!(
                    "reserved extension namespace: {}",
                    builder.namespace
                ));
            }
        }
        for (index, builder) in builders.iter().enumerate() {
            if builders[..index]
                .iter()
                .any(|earlier| earlier.namespace == builder.namespace)
            {
                return Err(format!(
                    "duplicate extension namespace: {}",
                    builder.namespace
                ));
            }
        }
        for builder in &builders {
            for (meta, _) in &builder.actions {
                if let Some(problem) = wire_name_problem(meta, Some(builder.namespace)) {
                    return Err(problem);
                }
            }
        }
        for builder in &builders {
            for (meta, _) in &builder.reads {
                if below(meta.name, builder.namespace, '_').is_none_or(str::is_empty) {
                    return Err(format!(
                        "read {} of extension {ns} does not start with {ns}_",
                        meta.name,
                        ns = builder.namespace
                    ));
                }
            }
        }
        for builder in &builders {
            let registered_code = |code: &str| {
                is_single(code, builder.namespace)
                    && builder.audit_codes.iter().any(|(own, _)| *own == code)
            };
            for (meta, _) in &builder.actions {
                if let Some(problem) =
                    audit_code_problem(meta, Some(builder.namespace), &registered_code)
                {
                    return Err(problem);
                }
            }
        }
        for builder in &builders {
            if let Some(problem) = key_form_problem(builder) {
                return Err(problem);
            }
        }
        if let Some(problem) = duplicate_key_problem(&builders) {
            return Err(problem);
        }
        Ok(Extensions {
            items: registered
                .iter()
                .map(|registered| {
                    let builder = &registered.builder;
                    ExtensionInfo {
                        namespace: builder.namespace,
                        label: registered.label.clone(),
                        version: registered.version,
                        actions: builder.actions.iter().map(|(meta, _)| *meta).collect(),
                        reads: builder.reads.iter().map(|(meta, _)| *meta).collect(),
                        messages: builder.messages.clone(),
                        capabilities: builder.capabilities.clone(),
                        audit_codes: builder.audit_codes.clone(),
                        target_kinds: builder.target_kinds.clone(),
                        resources: builder.resources.clone(),
                        slots: builder.slots.clone(),
                        tables: builder.tables.clone(),
                    }
                })
                .collect(),
        })
    }

    /// The extensions in registration order.
    pub(crate) fn iter(&self) -> impl Iterator<Item = &ExtensionInfo> {
        self.items.iter()
    }

    /// Every capability the extensions declare, in registration order.
    pub(crate) fn capabilities(&self) -> Vec<ExtensionCapability> {
        self.items
            .iter()
            .flat_map(|item| item.capabilities.iter().map(|(capability, _)| *capability))
            .collect()
    }

    /// Whether the extension with this namespace registers the audit code.
    pub(crate) fn has_audit_code(&self, namespace: &str, code: &str) -> bool {
        self.items
            .iter()
            .filter(|item| item.namespace == namespace)
            .any(|item| item.audit_codes.iter().any(|(own, _)| *own == code))
    }

    /// Whether a registered extension declares the audit code.
    pub(crate) fn knows_audit_code(&self, code: &str) -> bool {
        self.items
            .iter()
            .any(|item| item.audit_codes.iter().any(|(own, _)| *own == code))
    }

    /// Whether a registered extension declares the target kind.
    pub(crate) fn knows_target_kind(&self, kind: &TargetKind) -> bool {
        self.items
            .iter()
            .any(|item| item.target_kinds.iter().any(|(own, _)| own == kind))
    }
}

/// The first key of an extension that does not have its form, as the boot error says it.
fn key_form_problem(builder: &ExtensionBuilder) -> Option<String> {
    let namespace = builder.namespace;
    let invalid =
        |kind: &str, key: &str| format!("{kind} {key} of extension {namespace} is invalid");
    for (capability, _) in &builder.capabilities {
        if !is_dotted(capability.key(), namespace, is_key_segment) {
            return Some(invalid(CAPABILITY, capability.key()));
        }
    }
    for (code, _) in &builder.audit_codes {
        if !is_single(code, namespace) {
            return Some(invalid(AUDIT_CODE, code));
        }
    }
    for (kind, _) in &builder.target_kinds {
        let valid =
            matches!(kind, TargetKind::Extension(key) if is_single(key.as_str(), namespace));
        if !valid {
            return Some(invalid(TARGET_KIND, kind.as_str()));
        }
    }
    for (key, _) in &builder.messages {
        if !is_dotted(key, namespace, is_message_segment) {
            return Some(invalid(MESSAGE_KEY, key));
        }
    }
    for resource in &builder.resources {
        if !is_kebab(resource.name()) {
            return Some(format!(
                "resource {namespace}.{}: invalid resource name",
                resource.name()
            ));
        }
    }
    for slot in &builder.slots {
        if !is_kebab(slot.name()) {
            return Some(invalid(LEAF_SLOT, slot.name()));
        }
    }
    for table in &builder.tables {
        if !below(table, namespace, '_').is_some_and(is_key_segment) {
            return Some(invalid(TABLE, table));
        }
    }
    None
}

/// The first key that is registered twice, across every extension, as the boot error says it.
fn duplicate_key_problem(builders: &[&ExtensionBuilder]) -> Option<String> {
    fn first_repeat(keys: impl IntoIterator<Item = String>) -> Option<String> {
        let mut seen: Vec<String> = Vec::new();
        for key in keys {
            if seen.contains(&key) {
                return Some(key);
            }
            seen.push(key);
        }
        None
    }
    let handle = |namespace: &str, name: &str| format!("{namespace}.{name}");
    let kinds: [(&str, Vec<String>); 8] = [
        (
            CAPABILITY,
            builders
                .iter()
                .flat_map(|b| b.capabilities.iter().map(|(c, _)| c.key().to_owned()))
                .collect(),
        ),
        (
            AUDIT_CODE,
            builders
                .iter()
                .flat_map(|b| b.audit_codes.iter().map(|(c, _)| (*c).to_owned()))
                .collect(),
        ),
        (
            TARGET_KIND,
            builders
                .iter()
                .flat_map(|b| b.target_kinds.iter().map(|(k, _)| k.as_str().to_owned()))
                .collect(),
        ),
        (
            MESSAGE_KEY,
            builders
                .iter()
                .flat_map(|b| b.messages.iter().map(|(k, _)| (*k).to_owned()))
                .collect(),
        ),
        (
            RESOURCE,
            builders
                .iter()
                .flat_map(|b| b.resources.iter().map(|r| handle(b.namespace, r.name())))
                .collect(),
        ),
        (
            LEAF_SLOT,
            builders
                .iter()
                .flat_map(|b| b.slots.iter().map(|s| handle(b.namespace, s.name())))
                .collect(),
        ),
        (
            TABLE,
            builders
                .iter()
                .flat_map(|b| b.tables.iter().map(|t| (*t).to_owned()))
                .collect(),
        ),
        (
            READ,
            builders
                .iter()
                .flat_map(|b| b.reads.iter().map(|(meta, _)| meta.name.to_owned()))
                .collect(),
        ),
    ];
    kinds
        .into_iter()
        .find_map(|(kind, keys)| first_repeat(keys).map(|key| format!("duplicate {kind}: {key}")))
}

const CAPABILITY: &str = "capability key";
const AUDIT_CODE: &str = "audit code";
const TARGET_KIND: &str = "target kind";
const MESSAGE_KEY: &str = "message key";
const RESOURCE: &str = "resource";
const LEAF_SLOT: &str = "leaf slot";
const TABLE: &str = "table";
const READ: &str = "read";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_namespace_is_one_lowercase_word_of_2_to_24_characters() {
        for valid in ["kit", "shop", "ab", "forms2", "a23456789012345678901234"] {
            assert!(is_namespace_form(valid), "{valid}");
        }
        for invalid in [
            "",
            "k",
            "Kit",
            "kit_x",
            "kit-x",
            "2kit",
            "a234567890123456789012345",
        ] {
            assert!(!is_namespace_form(invalid), "{invalid}");
        }
        for reserved in ["users", "oxleaf", "leaf", "tokens", "audit"] {
            assert!(RESERVED.contains(&reserved), "{reserved}");
        }
    }

    #[test]
    fn the_keys_carry_the_namespace_in_their_form() {
        assert!(is_dotted("kit.stamps.view", "kit", is_key_segment));
        assert!(!is_dotted("stamps.view", "kit", is_key_segment));
        assert!(!is_dotted("kit.Stamps", "kit", is_key_segment));
        assert!(!is_dotted("kit.", "kit", is_key_segment));
        assert!(!is_dotted("kitx.stamps", "kit", is_key_segment));
        assert!(is_dotted("kit.label.required", "kit", is_message_segment));
        assert!(is_dotted("kit.sku.alreadyTaken", "kit", is_message_segment));
        assert!(is_single("kit.stamp_created", "kit"));
        assert!(!is_single("kit.stamp.created", "kit"));
        assert!(is_kebab("variant-card") && is_kebab("variants"));
        assert!(!is_kebab("Variants") && !is_kebab("variant--card") && !is_kebab("-x"));
        assert!(below("kit_stamps", "kit", '_').is_some_and(is_key_segment));
        assert!(!below("kit_Stamps", "kit", '_').is_some_and(is_key_segment));
        assert!(below("stamps", "kit", '_').is_none());
    }
}
