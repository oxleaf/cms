//! The limits storage enforces (docs/spec/storage.md 2.6, TC-STORAGE-09). A value above a limit
//! is rejected with the error the table names, and nothing is written; the text and search
//! limits cut silently.

#![allow(
    dead_code,
    reason = "the primitives and reads of the storage slice use them"
)]

/// The canonical size of one document envelope (4.1), in bytes: `DocumentTooLarge`.
pub(crate) const MAX_ENVELOPE_BYTES: usize = 1_048_576;

/// The depth of a leaf in the tree (the root leaf and a child of `/_data` have depth 1):
/// `TooDeep`.
pub(crate) const MAX_DEPTH: u32 = 32;

/// The length of a path, in bytes: `PathTooLong`.
pub(crate) const MAX_PATH_BYTES: usize = 1_024;

/// The length of a slug, in bytes; it holds no `/` and is empty only for the root leaf:
/// `InvalidSlug`.
pub(crate) const MAX_SLUG_BYTES: usize = 255;

/// A text index value and a text sort key keep their first 255 Unicode scalar values.
pub(crate) const MAX_TEXT_INDEX_CHARS: usize = 255;

/// The search text kept per document, in bytes of tokens, cut at a token boundary.
pub(crate) const MAX_SEARCH_TEXT_BYTES: usize = 65_536;

/// A search token keeps its first 64 Unicode scalar values.
pub(crate) const MAX_SEARCH_TOKEN_CHARS: usize = 64;

/// A search query string, in Unicode scalar values: `InvalidQuery` above it.
pub(crate) const MAX_SEARCH_QUERY_CHARS: usize = 200;

/// The tokens of a search query that are used.
pub(crate) const MAX_SEARCH_QUERY_TOKENS: usize = 16;

/// `per_page` of a paginated read, and `limit` of a leaf search: `InvalidQuery` outside.
pub(crate) const PER_PAGE: std::ops::RangeInclusive<u32> = 1..=200;

/// Order keys per query: `InvalidQuery` above.
pub(crate) const MAX_ORDER_KEYS: usize = 3;

/// Identifiers in `ids(...)`: `InvalidQuery` above.
pub(crate) const MAX_IDS: usize = 1_000;

/// Values in `where_in(...)`: `InvalidQuery` above.
pub(crate) const MAX_IN_VALUES: usize = 100;
