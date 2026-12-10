//! The admin bundle: the prebuilt files of `crates/oxleaf/admin-dist/`, embedded in the binary.

use std::borrow::Cow;
use std::path::{Path, PathBuf};

use serde_json::Value;
use sha2::{Digest, Sha256};

/// The URL prefix of the bundle's files.
pub const STATIC_BASE: &str = "/admin/_static/";

/// The admin bundle a site serves: the directory `admin-dist/` embedded when the crate compiled,
/// or a directory on disk (the test kit's empty or hand-made bundles).
#[derive(Clone, Debug)]
pub struct AdminBundle {
    source: Source,
}

#[derive(Clone, Debug)]
enum Source {
    Embedded(laravel::embed::Embedded),
    Dir(PathBuf),
}

impl AdminBundle {
    /// The bundle embedded in the crate.
    #[must_use]
    pub fn embedded() -> Self {
        AdminBundle {
            source: Source::Embedded(laravel::embed!("admin-dist")),
        }
    }

    /// A bundle read from a directory on disk.
    pub fn from_dir(path: impl AsRef<Path>) -> Self {
        AdminBundle {
            source: Source::Dir(path.as_ref().to_path_buf()),
        }
    }

    /// Whether the bundle has a `manifest.json` that parses.
    #[must_use]
    pub fn is_built(&self) -> bool {
        self.manifest().is_some()
    }

    /// The bundle version: the first 16 lowercase hexadecimal characters of the SHA-256 of
    /// `manifest.json`; `None` when the bundle is not built.
    #[must_use]
    pub fn version(&self) -> Option<String> {
        self.manifest()?;
        let bytes = self.file("manifest.json")?;
        Some(short_hash(&bytes))
    }

    /// A file of the bundle by its path below the bundle root (`assets/main-1a2b3c4d.js`).
    pub(crate) fn file(&self, path: &str) -> Option<Cow<'static, [u8]>> {
        if !plain_path(path) {
            return None;
        }
        match &self.source {
            Source::Embedded(files) => files.get(path).map(Cow::Borrowed),
            Source::Dir(dir) => std::fs::read(dir.join(path)).ok().map(Cow::Owned),
        }
    }

    /// `manifest.json`, parsed.
    pub(crate) fn manifest(&self) -> Option<Value> {
        let bytes = self.file("manifest.json")?;
        serde_json::from_slice::<Value>(&bytes)
            .ok()
            .filter(Value::is_object)
    }

    /// `build.json`, parsed.
    pub(crate) fn build_info(&self) -> Option<Value> {
        let bytes = self.file("build.json")?;
        serde_json::from_slice(&bytes).ok()
    }
}

/// The first 16 lowercase hexadecimal characters of the SHA-256 of `bytes`.
pub(crate) fn short_hash(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut hex = String::with_capacity(16);
    for byte in &digest[..8] {
        hex.push_str(&format!("{byte:02x}"));
    }
    hex
}

/// A relative path of plain segments: no empty, `.`-led, `..` or backslash segment and no NUL.
fn plain_path(path: &str) -> bool {
    !path.is_empty()
        && path.split('/').all(|segment| {
            !segment.is_empty() && !segment.starts_with('.') && !segment.contains(['\\', ':', '\0'])
        })
}

/// What the shell needs of the bundle, read once when the app registers its routes.
#[derive(Clone, Debug, Default)]
pub(crate) struct BundleFacts {
    /// The bundle version; `None` without a built bundle.
    pub(crate) version: Option<String>,
    /// The entry's module script, below the bundle root.
    pub(crate) script: Option<String>,
    /// The entry's stylesheets.
    pub(crate) styles: Vec<String>,
    /// The files the entry imports statically, for `modulepreload`.
    pub(crate) preloads: Vec<String>,
    /// The three favicon files of `build.json`: SVG, 32 and 16 pixels.
    pub(crate) icons: Option<[String; 3]>,
}

impl BundleFacts {
    pub(crate) fn of(bundle: &AdminBundle) -> BundleFacts {
        let Some(manifest) = bundle.manifest() else {
            return BundleFacts::default();
        };
        let entry = manifest.get("src/main.tsx");
        let strings = |value: Option<&Value>| -> Vec<String> {
            value
                .and_then(Value::as_array)
                .map(|items| {
                    items
                        .iter()
                        .filter_map(Value::as_str)
                        .map(str::to_owned)
                        .collect()
                })
                .unwrap_or_default()
        };
        let preloads = strings(entry.and_then(|entry| entry.get("imports")))
            .iter()
            .filter_map(|key| manifest.get(key)?.get("file")?.as_str())
            .map(str::to_owned)
            .collect();
        let icons = bundle.build_info().and_then(|info| {
            let icons = info.get("icons")?;
            let icon = |key: &str| icons.get(key)?.as_str().map(str::to_owned);
            Some([icon("svg")?, icon("png32")?, icon("png16")?])
        });
        BundleFacts {
            version: bundle.version(),
            script: entry
                .and_then(|entry| entry.get("file"))
                .and_then(Value::as_str)
                .map(str::to_owned),
            styles: strings(entry.and_then(|entry| entry.get("css"))),
            preloads,
            icons,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_embedded_bundle_is_built_exactly_when_the_directory_has_its_manifest() {
        let manifest = Path::new(env!("CARGO_MANIFEST_DIR")).join("admin-dist/manifest.json");

        assert_eq!(AdminBundle::embedded().is_built(), manifest.is_file());
    }

    #[test]
    fn a_path_must_be_plain() {
        for path in [
            "",
            "../x",
            "assets/../manifest.json",
            ".gitkeep",
            "a//b",
            "a\\b",
            "a\0b",
        ] {
            assert!(!plain_path(path), "{path:?}");
        }
        assert!(plain_path("assets/main-1a2b3c4d.js"));
    }

    #[test]
    fn an_empty_directory_is_no_bundle() {
        let dir =
            std::env::temp_dir().join(format!("oxleaf-bundle-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).expect("a directory");
        let bundle = AdminBundle::from_dir(&dir);

        assert!(!bundle.is_built());
        assert_eq!(bundle.version(), None);

        std::fs::write(dir.join("manifest.json"), "{}").expect("a manifest");
        assert!(bundle.is_built());
        assert_eq!(bundle.version().map(|version| version.len()), Some(16));
        std::fs::remove_dir_all(&dir).expect("removed");
    }
}
