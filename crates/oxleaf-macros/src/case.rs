//! Type handles from Rust identifiers (docs/spec/content-model.md 2.2).

/// The kebab-case form of a Rust identifier:
///
/// 1. Split into words before every uppercase letter that follows a lowercase letter or a digit,
///    and before the last letter of a run of uppercase letters when a lowercase letter follows it.
/// 2. Replace every `_` with a word boundary.
/// 3. Lowercase the words and join them with `-`.
pub(crate) fn kebab_case(identifier: &str) -> String {
    let identifier = identifier.strip_prefix("r#").unwrap_or(identifier);
    let characters: Vec<char> = identifier.chars().collect();
    let mut words: Vec<String> = vec![String::new()];
    for (index, &character) in characters.iter().enumerate() {
        if character == '_' {
            words.push(String::new());
            continue;
        }
        if character.is_uppercase() && index > 0 {
            let previous = characters[index - 1];
            let next = characters.get(index + 1).copied();
            let after_lower = previous.is_lowercase() || previous.is_ascii_digit();
            let ends_upper_run = previous.is_uppercase() && next.is_some_and(char::is_lowercase);
            if after_lower || ends_upper_run {
                words.push(String::new());
            }
        }
        if let Some(word) = words.last_mut() {
            word.extend(character.to_lowercase());
        }
    }
    words
        .into_iter()
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join("-")
}

/// The handle of a tab or a picker group: the identifier with `_` replaced by `-`.
pub(crate) fn identifier_handle(identifier: &str) -> String {
    identifier
        .strip_prefix("r#")
        .unwrap_or(identifier)
        .replace('_', "-")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_examples_of_the_spec() {
        for (identifier, handle) in [
            ("MenuItem", "menu-item"),
            ("Cta", "cta"),
            ("SEOGroup", "seo-group"),
            ("H2Block", "h2-block"),
            ("Longread", "longread"),
            ("long_read", "long-read"),
            ("BoxBlock", "box-block"),
            ("AudioBook", "audio-book"),
            ("AccordionPanel", "accordion-panel"),
            ("Mm", "mm"),
            ("Seo", "seo"),
            ("r#Type", "type"),
            ("ABC", "abc"),
            ("Block2", "block2"),
        ] {
            assert_eq!(kebab_case(identifier), handle, "{identifier}");
        }
    }

    #[test]
    fn a_tab_handle_replaces_underscores() {
        assert_eq!(identifier_handle("main_content"), "main-content");
        assert_eq!(identifier_handle("seo"), "seo");
    }
}
