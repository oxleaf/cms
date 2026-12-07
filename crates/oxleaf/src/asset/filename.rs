//! Filenames: how a name is normalized whenever it enters the library, and the suffix that makes a
//! taken name free.

/// The most characters a filename's stem keeps.
const MAX_STEM_CHARS: usize = 100;

/// A normalized filename, split into its stem and its extension.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Filename {
    pub(crate) stem: String,
    /// In ASCII lowercase; `None` when the name has no file type.
    pub(crate) extension: Option<String>,
    /// The stem was empty before it became `file`.
    pub(crate) empty_stem: bool,
}

impl Filename {
    /// `{stem}.{extension}`, or the stem alone without an extension.
    pub(crate) fn full(&self) -> String {
        match &self.extension {
            Some(extension) => format!("{}.{extension}", self.stem),
            None => self.stem.clone(),
        }
    }
}

/// Normalizes a filename: the text after its last `/` or `\`, split at its last `.` into a stem
/// and an extension (lowercased; no `.` or an empty extension means no file type); the stem by the
/// slug rule of the sites (lowercase, ASCII, every run of other characters one hyphen, no hyphen at
/// either end), cut to 100 characters without a trailing hyphen, and `file` when it is empty.
///
/// `My Photo (1).JPG` becomes `my-photo-1.jpg`.
pub(crate) fn normalize_filename(input: &str) -> Filename {
    let base = input.rsplit(['/', '\\']).next().unwrap_or(input);
    let (stem, extension) = match base.rsplit_once('.') {
        Some((stem, extension)) if !extension.is_empty() => {
            (stem, Some(extension.to_ascii_lowercase()))
        }
        Some((stem, _)) => (stem, None),
        None => (base, None),
    };
    let normalized = crate::site::tree::normalize(stem);
    let cut = match normalized.char_indices().nth(MAX_STEM_CHARS) {
        Some((at, _)) => normalized[..at].trim_end_matches('-').to_owned(),
        None => normalized,
    };
    let empty_stem = cut.is_empty();
    Filename {
        stem: if empty_stem { "file".to_owned() } else { cut },
        extension,
        empty_stem,
    }
}

/// The first name of `{stem}-1.{ext}`, `{stem}-2.{ext}`, … for which `taken` answers `false`;
/// `name` itself when it is free.
pub(crate) fn with_suffix(name: &str, taken: impl Fn(&str) -> bool) -> String {
    if !taken(name) {
        return name.to_owned();
    }
    let (stem, extension) = match name.rsplit_once('.') {
        Some((stem, extension)) => (stem, Some(extension)),
        None => (name, None),
    };
    (1u64..)
        .map(|n| match extension {
            Some(extension) => format!("{stem}-{n}.{extension}"),
            None => format!("{stem}-{n}"),
        })
        .find(|candidate| !taken(candidate))
        .unwrap_or_else(|| name.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_is_normalized_like_a_slug_with_its_extension_lowercased() {
        assert_eq!(
            normalize_filename("My Photo (1).JPG").full(),
            "my-photo-1.jpg"
        );
        assert_eq!(
            normalize_filename("C:\\tmp\\Straße.Png").full(),
            "strasse.png"
        );
        assert_eq!(normalize_filename("dir/.png").full(), "file.png");
        assert!(normalize_filename("dir/.png").empty_stem);
        assert_eq!(
            normalize_filename("archive.tar.GZ").full(),
            "archive-tar.gz"
        );
        assert_eq!(normalize_filename("noext").extension, None);
        assert_eq!(normalize_filename("trailing.").extension, None);
    }

    #[test]
    fn a_long_stem_is_cut_to_100_characters_without_a_trailing_hyphen() {
        let name = format!("{}-b.png", "a".repeat(99));
        let normalized = normalize_filename(&name);

        assert_eq!(normalized.stem, "a".repeat(99));
        assert_eq!(normalize_filename(&"x".repeat(150)).stem.len(), 100);
    }

    #[test]
    fn the_suffix_counts_up_from_1() {
        let taken = ["quad.png", "quad-1.png"];

        assert_eq!(
            with_suffix("quad.png", |name| taken.contains(&name)),
            "quad-2.png"
        );
        assert_eq!(
            with_suffix("free.png", |name| taken.contains(&name)),
            "free.png"
        );
    }
}
