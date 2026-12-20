//! The message keys of the document rules.
//!
//! Every rule names its key through one of the constants below, so no key is spelled twice. The
//! English and Dutch texts belong to the admin's bundles.

/// Every message key the document rules can produce, each once, without `validation.missingItem`
/// (the missing-item check of publishing owns that problem). `blocks.plural` is a text for the
/// client and never a problem key, but the admin's bundles need it, so it is here.
pub const MESSAGE_KEYS: &[&str] = &[
    REQUIRED,
    EMAIL,
    MAX_LENGTH,
    INT_RANGE,
    BLOCKS_MIN,
    BLOCKS_MAX,
    BLOCKS_PLURAL,
    BLOCKS_NOT_ALLOWED,
    INT_MIN,
    INT_MAX,
    INT,
    NUMBER_RANGE,
    NUMBER_MIN,
    NUMBER_MAX,
    NUMBER,
    DATE_TIME,
    DATE,
    OPTION,
    MAX_CHOICES,
    MIN_CHOICES,
    MIN_ITEMS,
    DUPLICATE,
    URL,
    URL_SUFFIX,
    PHONE,
    LINK_TYPE,
    EMBED_PROVIDER,
    EMBED_TITLE,
    TARGET_TYPE,
    ASSET_TYPE,
    SINGLE_LINE,
    CONTROL_CHARACTER,
    TYPE,
    UNKNOWN_FIELD,
    UID,
    NESTING,
    DOCUMENT_TOO_LARGE,
    RICH_TEXT,
];

/// `required` and empty (publish).
pub(crate) const REQUIRED: &str = "validation.required";
/// An email address that fails the email rule.
pub(crate) const EMAIL: &str = "validation.email";
/// Longer than `max`; args `max`.
pub(crate) const MAX_LENGTH: &str = "validation.maxLength";
/// An integer outside `min` to `max`; args `min`, `max`.
pub(crate) const INT_RANGE: &str = "validation.intRange";
/// Fewer blocks than `min` (publish); args `min`, `block`.
pub(crate) const BLOCKS_MIN: &str = "blocks.min";
/// More blocks, items or assets than `max`; args `max`.
pub(crate) const BLOCKS_MAX: &str = "blocks.max";
/// A text for the client, never a problem key.
pub(crate) const BLOCKS_PLURAL: &str = "blocks.plural";
/// A block type the field does not allow; args `block`.
pub(crate) const BLOCKS_NOT_ALLOWED: &str = "blocks.notAllowed";
/// An integer below `min`; args `min`.
pub(crate) const INT_MIN: &str = "validation.intMin";
/// An integer above `max`; args `max`.
pub(crate) const INT_MAX: &str = "validation.intMax";
/// Not a whole number in the integer range.
pub(crate) const INT: &str = "validation.int";
/// A decimal outside `min` to `max`; args `min`, `max`.
pub(crate) const NUMBER_RANGE: &str = "validation.numberRange";
/// A decimal below `min`; args `min`.
pub(crate) const NUMBER_MIN: &str = "validation.numberMin";
/// A decimal above `max`; args `max`.
pub(crate) const NUMBER_MAX: &str = "validation.numberMax";
/// Not a number.
pub(crate) const NUMBER: &str = "validation.number";
/// Not a valid date and time.
pub(crate) const DATE_TIME: &str = "validation.dateTime";
/// Not a valid date.
pub(crate) const DATE: &str = "validation.date";
/// Not one of the options.
pub(crate) const OPTION: &str = "validation.option";
/// More choices than `max`; args `max`.
pub(crate) const MAX_CHOICES: &str = "validation.maxChoices";
/// Fewer choices than `min` (publish); args `min`.
pub(crate) const MIN_CHOICES: &str = "validation.minChoices";
/// Fewer items than `min` (publish); args `min`.
pub(crate) const MIN_ITEMS: &str = "validation.minItems";
/// The same item twice.
pub(crate) const DUPLICATE: &str = "validation.duplicate";
/// Not a valid URL.
pub(crate) const URL: &str = "validation.url";
/// A page link's query or fragment is invalid.
pub(crate) const URL_SUFFIX: &str = "validation.urlSuffix";
/// Not a valid phone number.
pub(crate) const PHONE: &str = "validation.phone";
/// A link type the field does not allow.
pub(crate) const LINK_TYPE: &str = "validation.linkType";
/// An embed URL that names no video of a known provider.
pub(crate) const EMBED_PROVIDER: &str = "validation.embedProvider";
/// An embed without a title (publish).
pub(crate) const EMBED_TITLE: &str = "validation.embedTitle";
/// A target whose content type the field does not allow.
pub(crate) const TARGET_TYPE: &str = "validation.targetType";
/// An asset whose kind the field does not accept.
pub(crate) const ASSET_TYPE: &str = "validation.assetType";
/// A line break in a single-line text.
pub(crate) const SINGLE_LINE: &str = "validation.singleLine";
/// A string that breaks the string rule.
pub(crate) const CONTROL_CHARACTER: &str = "validation.controlCharacter";
/// An input value of the wrong JSON type.
pub(crate) const TYPE: &str = "validation.type";
/// A key the description does not know.
pub(crate) const UNKNOWN_FIELD: &str = "validation.unknownField";
/// An invalid or repeated `_uid`.
pub(crate) const UID: &str = "validation.uid";
/// Blocks and lists nested deeper than 8 levels; args `max`.
pub(crate) const NESTING: &str = "validation.nesting";
/// A document larger than its limit; args `max_bytes`.
pub(crate) const DOCUMENT_TOO_LARGE: &str = "validation.documentTooLarge";
/// A structural problem of a rich text value; args `reason`, `at`.
pub(crate) const RICH_TEXT: &str = "validation.richText";
