//! What `oxleaf:install` does to an app's source tree: the preconditions, the nine steps and the
//! next steps. It reads and writes files under the app's root and nothing else: it runs no
//! program and opens no connection.

use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use crate::render::scaffold as adapters;

/// The default origin of a site whose files name no `APP_URL`.
const DEFAULT_ORIGIN: &str = "http://localhost:8000";

/// The line the `gitignore` step adds: the default local asset disk's directory.
const ASSET_DIRECTORY: &str = "/storage/app/oxleaf-assets/";

/// The marker of the scaffold's line that `--site` and `--locale` change.
const SITE_MARKER: &str = "// oxleaf:install site";

/// What the scaffold files hold, as the crate ships them. The registrations of `src/oxleaf.rs`
/// come with the adapters (`crate::render::scaffold`).
mod scaffold {
    pub(super) const PAGE_VUE: &str = include_str!("scaffold/Page.vue");
    pub(super) const PAGE_TSX: &str = include_str!("scaffold/Page.tsx");
    pub(super) const PAGE_HTML: &str = include_str!("scaffold/page.html");
    pub(super) const TEXT_VUE: &str = include_str!("scaffold/Text.vue");
    pub(super) const TEXT_TSX: &str = include_str!("scaffold/Text.tsx");
    pub(super) const TEXT_HTML: &str = include_str!("scaffold/text.html");
}

/// The renderer the scaffold registers.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Renderer {
    /// The adapter whose pages are JavaScript components under `resources/js`.
    Components,
    /// The adapter whose pages are templates under `resources/views`.
    Templates,
}

impl Renderer {
    /// The renderer of an adapter's cargo feature name.
    pub(crate) fn of(name: &str) -> Option<Renderer> {
        if name == adapters::COMPONENTS.feature {
            Some(Renderer::Components)
        } else if name == adapters::TEMPLATES.feature {
            Some(Renderer::Templates)
        } else {
            None
        }
    }

    /// The scaffold of `src/oxleaf.rs` that registers it.
    fn registration(self) -> &'static str {
        match self {
            Renderer::Components => adapters::COMPONENTS.registration,
            Renderer::Templates => adapters::TEMPLATES.registration,
        }
    }
}

/// The options of one run.
#[derive(Clone, Debug)]
pub(crate) struct Options {
    pub(crate) root: PathBuf,
    pub(crate) renderer: Option<Renderer>,
    pub(crate) site: String,
    pub(crate) locale: String,
}

/// How a step ended.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Status {
    Created,
    Updated,
    Unchanged,
    Manual,
}

impl Status {
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Status::Created => "created",
            Status::Updated => "updated",
            Status::Unchanged => "unchanged",
            Status::Manual => "manual",
        }
    }
}

/// One step of the plan: its status, the path it names, and what it writes or asks for.
#[derive(Clone, Debug)]
pub(crate) struct Step {
    pub(crate) name: &'static str,
    pub(crate) status: Status,
    /// The path relative to the root, or `-`.
    pub(crate) path: String,
    /// The file's new content, for `created` and `updated`.
    write: Option<String>,
    /// The text to add by hand, for `manual`.
    pub(crate) manual: Option<String>,
}

impl Step {
    fn unchanged(name: &'static str, path: &str) -> Step {
        Step {
            name,
            status: Status::Unchanged,
            path: path.to_owned(),
            write: None,
            manual: None,
        }
    }

    fn write(name: &'static str, path: &str, status: Status, content: String) -> Step {
        Step {
            name,
            status,
            path: path.to_owned(),
            write: Some(content),
            manual: None,
        }
    }

    fn manual(name: &'static str, path: &str, text: String) -> Step {
        Step {
            name,
            status: Status::Manual,
            path: path.to_owned(),
            write: None,
            manual: Some(text),
        }
    }
}

/// The steps of a run and its next steps.
#[derive(Clone, Debug)]
pub(crate) struct Plan {
    root: PathBuf,
    pub(crate) steps: Vec<Step>,
    pub(crate) next: Vec<String>,
}

impl Plan {
    /// Whether a step needs a hand: the run then exits with 11.
    pub(crate) fn has_manual(&self) -> bool {
        self.steps.iter().any(|step| step.status == Status::Manual)
    }

    /// Writes every `created` and `updated` file, each through a temporary file and a rename.
    ///
    /// # Errors
    ///
    /// The path and the error of the first file that cannot be written.
    pub(crate) fn apply(&self) -> Result<(), String> {
        for step in &self.steps {
            if let Some(content) = &step.write {
                write_atomic(&self.root.join(&step.path), content)
                    .map_err(|error| format!("cannot write {}: {error}", step.path))?;
            }
        }
        Ok(())
    }

    /// The lines of the plain output: one per step, the next steps and one block per manual step.
    pub(crate) fn lines(&self) -> Vec<String> {
        let mut lines: Vec<String> = self
            .steps
            .iter()
            .map(|step| format!("{} {} {}", step.status.as_str(), step.name, step.path))
            .collect();
        lines.push(String::new());
        lines.push("Next steps:".to_owned());
        for (n, next) in self.next.iter().enumerate() {
            lines.push(format!("  {}. {next}", n + 1));
        }
        for step in &self.steps {
            if let Some(text) = &step.manual {
                lines.push(String::new());
                lines.push(format!("Manual step {}:", step.name));
                lines.push(format!("  Add to {}:", step.path));
                lines.extend(text.lines().map(|line| format!("  {line}")));
            }
        }
        lines
    }

    /// The JSON output: `steps`, `manual` and `next`.
    pub(crate) fn json(&self) -> Value {
        json!({
            "steps": self
                .steps
                .iter()
                .map(|step| json!({
                    "step": step.name,
                    "status": step.status.as_str(),
                    "path": step.path,
                }))
                .collect::<Vec<Value>>(),
            "manual": self
                .steps
                .iter()
                .filter_map(|step| step.manual.as_ref().map(|text| json!({
                    "step": step.name,
                    "path": step.path,
                    "text": text,
                })))
                .collect::<Vec<Value>>(),
            "next": self.next,
        })
    }
}

/// The frontend of an app with the components adapter, from its `package.json`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Frontend {
    Vue,
    React,
    /// Neither or both of `vue` and `react`.
    Unknown,
}

/// Checks the preconditions and plans the steps. Reads files under the root; writes nothing.
///
/// # Errors
///
/// One message per failed precondition, in their order.
pub(crate) fn plan(options: &Options) -> Result<Plan, Vec<String>> {
    let root = &options.root;
    let mut problems = Vec::new();

    // P1: the manifest lists `oxleaf`.
    let features = read(root, "Cargo.toml").and_then(|manifest| oxleaf_dependency(&manifest));
    if features.is_none() {
        problems.push("Cargo.toml has no dependency on oxleaf".to_owned());
    }
    // P2: `src/app.rs` registers the provider.
    let app = read(root, "src/app.rs").filter(|app| {
        app.contains("OxleafServiceProvider::installer()")
            || app.contains("OxleafServiceProvider::new(")
    });
    if app.is_none() {
        problems.push("src/app.rs does not register OxleafServiceProvider".to_owned());
    }
    // P3: a renderer is known. Without the dependency its features say nothing, and P1 already
    // failed.
    let renderer = options.renderer.or_else(|| {
        let renderers: Vec<Renderer> = features
            .iter()
            .flatten()
            .filter_map(|feature| Renderer::of(feature))
            .collect();
        match renderers.as_slice() {
            [one] => Some(*one),
            _ => None,
        }
    });
    if renderer.is_none() && features.is_some() {
        problems.push(adapters::CHOOSE.to_owned());
    }
    // P4: the site handle and the locale.
    if !crate::site::is_type_handle(&options.site) {
        problems.push("--site must be a handle such as \"main\"".to_owned());
    }
    let locale = Some(options.locale.as_str())
        .filter(|tag| (2..=35).contains(&tag.len()))
        .and_then(crate::site::canonical_locale);
    if locale.is_none() {
        problems.push("--locale must be a language tag such as \"en\"".to_owned());
    }

    let (Some(app), Some(renderer), Some(locale), true) =
        (app, renderer, locale, problems.is_empty())
    else {
        return Err(problems);
    };

    let frontend = match renderer {
        Renderer::Components => frontend(read(root, "package.json").as_deref()),
        Renderer::Templates => Frontend::Unknown,
    };
    let env_file = read(root, ".env");
    let env_example = read(root, ".env.example");
    let origin = [env_file.as_deref(), env_example.as_deref()]
        .into_iter()
        .flatten()
        .find_map(app_url)
        .unwrap_or_else(|| DEFAULT_ORIGIN.to_owned());

    let steps = vec![
        oxleaf_rs(root, renderer, &options.site, &locale),
        app_provider(&app),
        crate_mod(root),
        env_step(
            "env.example",
            ".env.example",
            env_example,
            true,
            &options.site,
        ),
        env_step("env", ".env", env_file, false, &options.site),
        gitignore(root),
        frontend_step(root, "page", renderer, frontend),
        frontend_step(root, "block", renderer, frontend),
        Step::unchanged("migrations", "-"),
    ];
    Ok(Plan {
        root: root.clone(),
        steps,
        next: next_steps(renderer, frontend, &origin),
    })
}

/// The step `oxleaf.rs`: the scaffold, when the app has no `src/oxleaf.rs`.
fn oxleaf_rs(root: &Path, renderer: Renderer, site: &str, locale: &str) -> Step {
    const PATH: &str = "src/oxleaf.rs";
    if root.join(PATH).exists() {
        return Step::unchanged("oxleaf.rs", PATH);
    }
    Step::write(
        "oxleaf.rs",
        PATH,
        Status::Created,
        registration(renderer.registration(), site, locale),
    )
}

/// The scaffold with the site's handle and locale on its marked line.
fn registration(template: &str, site: &str, locale: &str) -> String {
    template
        .split_inclusive('\n')
        .map(|line| {
            if line.contains(SITE_MARKER) {
                line.replace("group.site(\"main\"", &format!("group.site(\"{site}\""))
                    .replace(".locale(\"en\")", &format!(".locale(\"{locale}\")"))
            } else {
                line.to_owned()
            }
        })
        .collect()
}

/// The step `app.provider`: the first `installer()` registration becomes `new(…)`.
fn app_provider(app: &str) -> Step {
    const PATH: &str = "src/app.rs";
    const INSTALLER: &str = "OxleafServiceProvider::installer()";
    if app.contains("OxleafServiceProvider::new(") {
        return Step::unchanged("app.provider", PATH);
    }
    Step::write(
        "app.provider",
        PATH,
        Status::Updated,
        app.replacen(
            INSTALLER,
            "OxleafServiceProvider::new(crate::oxleaf::configure)",
            1,
        ),
    )
}

/// The step `crate.mod`: `mod oxleaf;` on the line after `mod app;`, in `src/lib.rs` when it
/// declares the app module, else in `src/main.rs`.
fn crate_mod(root: &Path) -> Step {
    for path in ["src/lib.rs", "src/main.rs"] {
        let Some(source) = read(root, path) else {
            continue;
        };
        let Some((end, indent, visibility)) = app_module(&source) else {
            continue;
        };
        if declares_oxleaf(&source) {
            return Step::unchanged("crate.mod", path);
        }
        let line = format!("{indent}{visibility}mod oxleaf;\n");
        let mut updated = source.clone();
        if end == source.len() && !source.ends_with('\n') {
            updated.push('\n');
            updated.push_str(line.trim_end_matches('\n'));
        } else {
            updated.insert_str(end, &line);
        }
        return Step::write("crate.mod", path, Status::Updated, updated);
    }
    let path = if root.join("src/main.rs").exists() || !root.join("src/lib.rs").exists() {
        "src/main.rs"
    } else {
        "src/lib.rs"
    };
    Step::manual("crate.mod", path, "mod oxleaf;".to_owned())
}

/// The line `mod app;` of a crate root: the byte offset after it (its newline included), its
/// indentation and its visibility with a trailing space (`""` or `"pub "`).
fn app_module(source: &str) -> Option<(usize, String, String)> {
    let mut offset = 0;
    for line in source.split_inclusive('\n') {
        offset += line.len();
        let text = line.trim_end_matches(['\n', '\r']);
        let trimmed = text.trim_start();
        if let Some(visibility) = trimmed.strip_suffix("mod app;")
            && is_visibility(visibility)
        {
            let indent = text[..text.len() - trimmed.len()].to_owned();
            let visibility = match visibility.trim_end() {
                "" => String::new(),
                written => format!("{written} "),
            };
            return Some((offset, indent, visibility));
        }
    }
    None
}

/// Whether a crate root already declares the module `oxleaf`.
fn declares_oxleaf(source: &str) -> bool {
    source.lines().any(|line| {
        line.trim()
            .strip_suffix("mod oxleaf;")
            .is_some_and(is_visibility)
    })
}

/// Whether the text before `mod` on a line is nothing or a visibility such as `pub `.
fn is_visibility(text: &str) -> bool {
    text.is_empty() || (text.starts_with("pub") && text.ends_with(char::is_whitespace))
}

/// The steps `env.example` and `env`: the site's variable, appended when no line starts with its
/// name. A missing file is created only for `env.example`.
fn env_step(
    name: &'static str,
    path: &str,
    content: Option<String>,
    create: bool,
    site: &str,
) -> Step {
    let variable = crate::site::url_variable(site);
    let Some(content) = content else {
        if !create {
            return Step::unchanged(name, path);
        }
        let value = DEFAULT_ORIGIN;
        return Step::write(
            name,
            path,
            Status::Created,
            format!("# Oxleaf: the origin of the site \"{site}\"\n{variable}={value}\n"),
        );
    };
    if content.lines().any(|line| line.starts_with(&variable)) {
        return Step::unchanged(name, path);
    }
    let value = app_url(&content).unwrap_or_else(|| DEFAULT_ORIGIN.to_owned());
    let mut updated = content;
    if !updated.is_empty() && !updated.ends_with('\n') {
        updated.push('\n');
    }
    if !updated.is_empty() {
        updated.push('\n');
    }
    updated.push_str(&format!(
        "# Oxleaf: the origin of the site \"{site}\"\n{variable}={value}\n"
    ));
    Step::write(name, path, Status::Updated, updated)
}

/// The value of an environment file's `APP_URL`, without quotes.
fn app_url(content: &str) -> Option<String> {
    content.lines().find_map(|line| {
        let value = line.trim().strip_prefix("APP_URL=")?.trim();
        let value = value
            .strip_prefix('"')
            .and_then(|rest| rest.strip_suffix('"'))
            .or_else(|| {
                value
                    .strip_prefix('\'')
                    .and_then(|rest| rest.strip_suffix('\''))
            })
            .unwrap_or(value);
        (!value.is_empty()).then(|| value.trim_end_matches('/').to_owned())
    })
}

/// The step `gitignore`: the asset directory's line, when the file exists without it.
fn gitignore(root: &Path) -> Step {
    const PATH: &str = ".gitignore";
    let Some(content) = read(root, PATH) else {
        return Step::unchanged("gitignore", PATH);
    };
    if content.lines().any(|line| line.trim() == ASSET_DIRECTORY) {
        return Step::unchanged("gitignore", PATH);
    }
    let mut updated = content;
    if !updated.is_empty() && !updated.ends_with('\n') {
        updated.push('\n');
    }
    updated.push_str(ASSET_DIRECTORY);
    updated.push('\n');
    Step::write("gitignore", PATH, Status::Updated, updated)
}

/// The steps `page` and `block`: the first page and the component or template of the block
/// `text`, when the file does not exist.
fn frontend_step(root: &Path, name: &'static str, renderer: Renderer, frontend: Frontend) -> Step {
    let page = name == "page";
    let (path, content) = match (renderer, frontend, page) {
        (Renderer::Templates, _, true) => ("resources/views/page.html", scaffold::PAGE_HTML),
        (Renderer::Templates, _, false) => {
            ("resources/views/blocks/text.html", scaffold::TEXT_HTML)
        }
        (Renderer::Components, Frontend::Vue, true) => {
            ("resources/js/pages/Page.vue", scaffold::PAGE_VUE)
        }
        (Renderer::Components, Frontend::Vue, false) => {
            ("resources/js/blocks/Text.vue", scaffold::TEXT_VUE)
        }
        (Renderer::Components, Frontend::React, true) => {
            ("resources/js/pages/Page.tsx", scaffold::PAGE_TSX)
        }
        (Renderer::Components, Frontend::React, false) => {
            ("resources/js/blocks/Text.tsx", scaffold::TEXT_TSX)
        }
        (Renderer::Components, Frontend::Unknown, true) => {
            return Step::manual(
                name,
                "resources/js/pages",
                "A page component named Page for the content type page: Page.vue with \
                 @oxleaf/vue, or Page.tsx with @oxleaf/react. package.json lists neither or \
                 both of vue and react."
                    .to_owned(),
            );
        }
        (Renderer::Components, Frontend::Unknown, false) => {
            return Step::manual(
                name,
                "resources/js/blocks",
                "A block component named Text for the block text: Text.vue with @oxleaf/vue, \
                 or Text.tsx with @oxleaf/react. package.json lists neither or both of vue and \
                 react."
                    .to_owned(),
            );
        }
    };
    if root.join(path).exists() {
        return Step::unchanged(name, path);
    }
    Step::write(name, path, Status::Created, content.to_owned())
}

/// The frontend a `package.json` names: `vue` or `react` among its dependencies.
pub(crate) fn frontend(package: Option<&str>) -> Frontend {
    let package: Value = package
        .and_then(|text| serde_json::from_str(text).ok())
        .unwrap_or(Value::Null);
    let lists = |name: &str| {
        ["dependencies", "devDependencies"]
            .iter()
            .any(|group| package[group].get(name).is_some())
    };
    match (lists("vue"), lists("react")) {
        (true, false) => Frontend::Vue,
        (false, true) => Frontend::React,
        _ => Frontend::Unknown,
    }
}

/// What the developer runs next.
fn next_steps(renderer: Renderer, frontend: Frontend, origin: &str) -> Vec<String> {
    let mut next = vec![
        "cargo run -- migrate".to_owned(),
        "cargo run -- oxleaf:user --email <email> --name <name>".to_owned(),
        "cargo run -- oxleaf:schema:snapshot".to_owned(),
    ];
    if renderer == Renderer::Components {
        next.push(
            match frontend {
                Frontend::Vue => adapters::NEXT_VUE,
                Frontend::React => adapters::NEXT_REACT,
                Frontend::Unknown => adapters::NEXT_UNKNOWN,
            }
            .to_owned(),
        );
    }
    next.push(format!("Open {origin}/admin"));
    next
}

/// The features of the manifest's `oxleaf` dependency, or `None` when it lists no such dependency.
/// Reads `[dependencies]` (an `oxleaf = …` line, its dotted keys or an inline table) and
/// `[dependencies.oxleaf]`.
fn oxleaf_dependency(manifest: &str) -> Option<Vec<String>> {
    let lines: Vec<String> = manifest.lines().map(strip_comment).collect();
    let mut section = String::new();
    let mut found: Option<Vec<String>> = None;
    let mut index = 0;
    while index < lines.len() {
        let line = lines[index].trim();
        index += 1;
        if line.starts_with('[') {
            section = line
                .trim_start_matches('[')
                .trim_end_matches(']')
                .trim()
                .replace(' ', "");
            if section == "dependencies.oxleaf" {
                found.get_or_insert_with(Vec::new);
            }
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let key = key.trim().trim_matches('"');
        // A value whose brackets or braces continue on the next lines.
        let mut value = value.to_owned();
        while !balanced(&value) && index < lines.len() {
            value.push(' ');
            value.push_str(&lines[index]);
            index += 1;
        }
        let features = match (section.as_str(), key) {
            ("dependencies", "oxleaf") => features_of(&value),
            ("dependencies", "oxleaf.features") | ("dependencies.oxleaf", "features") => {
                quoted(&value)
            }
            ("dependencies", other) if other.starts_with("oxleaf.") => Vec::new(),
            _ => continue,
        };
        found.get_or_insert_with(Vec::new).extend(features);
    }
    found
}

/// A line without its comment: the text before a `#` outside a string.
fn strip_comment(line: &str) -> String {
    let mut in_string: Option<char> = None;
    for (index, character) in line.char_indices() {
        match (in_string, character) {
            (None, '#') => return line[..index].to_owned(),
            (None, '"' | '\'') => in_string = Some(character),
            (Some(open), close) if open == close => in_string = None,
            _ => {}
        }
    }
    line.to_owned()
}

/// Whether every `[` and `{` of a value is closed.
fn balanced(value: &str) -> bool {
    let opened = value.matches(['[', '{']).count();
    let closed = value.matches([']', '}']).count();
    opened <= closed
}

/// The features of an inline dependency value: the strings of its `features = [ … ]`.
fn features_of(value: &str) -> Vec<String> {
    let Some(start) = value.find("features") else {
        return Vec::new();
    };
    let rest = &value[start..];
    let (Some(open), Some(close)) = (rest.find('['), rest.find(']')) else {
        return Vec::new();
    };
    if close < open {
        return Vec::new();
    }
    quoted(&rest[open..=close])
}

/// The quoted strings of a TOML array.
fn quoted(value: &str) -> Vec<String> {
    value
        .split(['"', '\''])
        .skip(1)
        .step_by(2)
        .map(str::to_owned)
        .collect()
}

/// A file under the root as text, or `None` when it cannot be read.
fn read(root: &Path, path: &str) -> Option<String> {
    std::fs::read_to_string(root.join(path)).ok()
}

/// Writes `content` to `path` through a temporary file in the same directory that then replaces
/// it, so an interrupted run leaves no half-written file; creates the directory when needed.
fn write_atomic(path: &Path, content: &str) -> std::io::Result<()> {
    let directory = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    std::fs::create_dir_all(directory)?;
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    let temporary = directory.join(format!(".{name}.{}.tmp", std::process::id()));
    std::fs::write(&temporary, content)
        .and_then(|()| std::fs::rename(&temporary, path))
        .inspect_err(|_| {
            let _ = std::fs::remove_file(&temporary);
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_oxleaf_dependency_and_its_features_are_read_from_the_manifest() {
        let [components, templates] = adapters::FEATURES;
        let inline = format!(
            "[package]\nname = \"a\"\n\n[dependencies]\nlaravel-rust = \"=0.4.0\"\n\
             oxleaf = {{ version = \"=0.1.0\", features = [\"{components}\"] }} # the CMS\n"
        );
        assert_eq!(
            oxleaf_dependency(&inline),
            Some(vec![components.to_owned()])
        );
        let plain = "[dependencies]\noxleaf = \"0.1\"\n";
        assert_eq!(oxleaf_dependency(plain), Some(Vec::new()));
        let table = format!(
            "[dependencies.oxleaf]\nversion = \"0.1\"\nfeatures = [\n  \"{components}\",\n  \
             \"{templates}\",\n]\n"
        );
        assert_eq!(
            oxleaf_dependency(&table),
            Some(vec![components.to_owned(), templates.to_owned()])
        );
        let other =
            "[dependencies]\noxleaf-macros = \"0.1\"\n[dev-dependencies]\noxleaf = \"0.1\"\n";
        assert_eq!(oxleaf_dependency(other), None);
    }

    #[test]
    fn the_app_module_line_gives_the_place_and_the_visibility_of_the_new_one() {
        assert_eq!(
            app_module("mod app;\n\nfn main() {}\n"),
            Some((9, String::new(), String::new()))
        );
        assert_eq!(
            app_module("//! Docs.\n\npub mod app;\n"),
            Some((24, String::new(), "pub ".to_owned()))
        );
        assert_eq!(app_module("mod application;\n"), None);
        assert!(declares_oxleaf("mod app;\npub mod oxleaf;\n"));
        assert!(!declares_oxleaf("mod app;\n// mod oxleaf;\n"));
    }

    #[test]
    fn the_site_line_of_the_scaffold_takes_the_handle_and_the_locale() {
        let scaffold = Renderer::Components.registration();
        let written = registration(scaffold, "shop", "nl");
        assert!(
            written.contains("group.site(\"shop\", |site| site.name(\"Website\").locale(\"nl\"));"),
            "{written}"
        );
        assert!(written.contains("ox.site_group(\"main\""), "{written}");
        assert_eq!(registration(scaffold, "main", "en"), scaffold);
    }
}
