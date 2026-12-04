//! Admin search (docs/spec/storage.md 11): the tokens storage computes itself, and the data
//! types of the search read contract.
//!
//! Both databases are used as plain token indexes: storage hands each engine the tokens of
//! [`tokens`], so neither Postgres' text search configurations nor FTS5's tokenizer shape a
//! result. The same function is applied to what is indexed and to what is searched for. The
//! reads themselves are [`StorageRead::search_leaves`](crate::storage::StorageRead::search_leaves)
//! and [`StorageRead::search_assets`](crate::storage::StorageRead::search_assets).

use unicode_normalization::UnicodeNormalization as _;
use unicode_properties::{GeneralCategoryGroup, UnicodeGeneralCategory as _};

use crate::id::AssetId;
use crate::query::ReadScope;
use crate::storage::LeafSummary;

/// The most Unicode scalar values a search token keeps (docs/spec/storage.md 2.6).
const TOKEN_CHARS: usize = 64;

/// The search tokens of a text, in order (docs/spec/storage.md 11.2):
///
/// 1. lowercase with the full Unicode lowercase mapping;
/// 2. replace `ß` by `ss`, `æ` by `ae`, `œ` by `oe`, `ø` by `o`, `đ` by `d`, `ł` by `l`, `ı` by
///    `i` and `þ` by `th`;
/// 3. normalize to NFKD;
/// 4. remove every character of the general category Mark (Mn, Mc, Me);
/// 5. a token is a maximal run of alphanumeric characters (`char::is_alphanumeric`); every other
///    character separates tokens;
/// 6. cut each token to its first 64 scalar values.
///
/// There is no stemming and no stop word list.
#[must_use]
pub fn tokens(text: &str) -> Vec<String> {
    let mut replaced = String::with_capacity(text.len());
    for c in text.to_lowercase().chars() {
        match c {
            'ß' => replaced.push_str("ss"),
            'æ' => replaced.push_str("ae"),
            'œ' => replaced.push_str("oe"),
            'ø' => replaced.push('o'),
            'đ' => replaced.push('d'),
            'ł' => replaced.push('l'),
            'ı' => replaced.push('i'),
            'þ' => replaced.push_str("th"),
            c => replaced.push(c),
        }
    }

    let mut tokens = Vec::new();
    let mut token = String::new();
    let mut length = 0;
    let decomposed = replaced
        .nfkd()
        .filter(|c| c.general_category_group() != GeneralCategoryGroup::Mark);
    for c in decomposed {
        if c.is_alphanumeric() {
            if length < TOKEN_CHARS {
                token.push(c);
                length += 1;
            }
        } else if !token.is_empty() {
            tokens.push(std::mem::take(&mut token));
            length = 0;
        }
    }
    if !token.is_empty() {
        tokens.push(token);
    }
    tokens
}

/// The tokens of a text joined by single spaces: the title key, the sort key (before its cut to
/// 255 scalar values) and the normalized query.
#[must_use]
pub fn key(text: &str) -> String {
    tokens(text).join(" ")
}

// --- The search read contract (11.5, 11.6) ------------------------------------------------------

/// How a hit matched (docs/spec/storage.md 11.5), in rank order: the first that holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MatchTier {
    /// The document's title key equals the query's key.
    Exact,
    /// The title key starts with the query's key.
    Prefix,
    /// Every query token matches in the title column.
    Title,
    /// At least one token matches only outside the title column.
    Text,
}

/// A search over the working drafts of leaves (docs/spec/storage.md 11.6).
#[derive(Clone, Debug)]
pub struct LeafSearch {
    pub q: String,
    /// One site ("This site") or several ("All my sites"); the order breaks ties.
    pub sites: Vec<String>,
    pub scope: ReadScope,
    pub content_types: Option<Vec<String>>,
    /// Also match placeholders by their display title (pickers, lists).
    pub include_absent: bool,
    /// 1 to 200.
    pub limit: u32,
    pub offset: u32,
}

/// One page of hits, with the number of matches before `limit` and `offset`.
#[derive(Clone, Debug)]
pub struct SearchPage<H> {
    pub items: Vec<H>,
    pub total: u64,
}

/// A leaf that matched on one site.
#[derive(Clone, Debug)]
pub struct LeafHit {
    pub leaf: LeafSummary,
    pub tier: MatchTier,
}

/// Which columns a token of an asset search may match in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AssetProfile {
    /// Filename and folder: the command palette (docs/spec/admin-ux.md 5.20).
    Palette,
    /// Filename, title and alt text on any site: the asset library and the asset picker.
    Library,
}

/// A search over the asset search documents.
#[derive(Clone, Debug)]
pub struct AssetSearch {
    pub q: String,
    pub profile: AssetProfile,
    /// `None`: every match, at most 10,000.
    pub limit: Option<u32>,
}

/// An asset that matched.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AssetHit {
    pub asset: AssetId,
    pub tier: MatchTier,
}

/// The search document of an asset (docs/spec/storage.md 11.7), which docs/spec/assets.md
/// supplies with every asset write.
#[derive(Clone, Debug, PartialEq)]
pub struct AssetSearchDoc {
    pub asset: AssetId,
    pub filename: String,
    /// The folder path; empty for the root.
    pub folder: String,
    /// The asset's title and its alt text on every site, empty strings left out.
    pub texts: Vec<String>,
    pub updated_at: chrono::DateTime<chrono::Utc>,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(text: &str) -> Vec<String> {
        tokens(text)
    }

    #[test]
    fn tokens_follow_the_six_steps() {
        assert_eq!(words("Hello Oxleaf"), ["hello", "oxleaf"]);
        assert_eq!(words("hero-mountains.jpg"), ["hero", "mountains", "jpg"]);
        assert_eq!(words("Categorieën"), ["categorieen"]);
        assert_eq!(words("Release notes 0.1"), ["release", "notes", "0", "1"]);
        assert_eq!(words("Straße & Søn"), ["strasse", "son"]);
        assert_eq!(words("ada@oxleaf.test"), ["ada", "oxleaf", "test"]);
        assert_eq!(words("İstanbul"), ["istanbul"]);
        assert_eq!(words("ﬁne x²"), ["fine", "x2"]);
        assert_eq!(words("Привет, мир!"), ["привет", "мир"]);
        assert!(words("   ").is_empty());
        assert_eq!(key("  Écho—TWO "), "echo two");
    }

    #[test]
    fn the_replacements_of_step_2_apply_after_lowercasing() {
        assert_eq!(
            key("ÆSIR Œuvre ØRE Đak Łódź Iı ÞOR"),
            "aesir oeuvre ore dak lodz ii thor"
        );
    }

    #[test]
    fn a_token_keeps_its_first_64_scalar_values() {
        let long = "é".repeat(70);
        let cut = tokens(&format!("{long} b"));
        assert_eq!(cut, ["e".repeat(64), "b".to_owned()]);
    }
}
