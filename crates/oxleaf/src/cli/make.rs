//! Developer commands for starter, installed and custom layouts.
//! The compiled app is the source of the schema. Rebuild it before generating either output.

use std::fs;
use std::io::{self, Write as _};
use std::path::Path;

use laravel::console::{Command, Console, clap};
use laravel::process::Process;
use laravel::str::Str as _;
use laravel::time::ToSpan as _;
use serde_json::json;

use super::{schema, types};
use crate::delivery::Delivery;
use crate::install::{Frontend, Renderer, frontend};
use crate::schema::SchemaDescription;

#[derive(clap::Args, Debug)]
struct Options {
    /// A PascalCase Rust name. Omit it for a prompt in an interactive terminal.
    name: Option<String>,
    /// Create only the declaration and template, then show how to register them.
    #[arg(long)]
    standalone: bool,
    /// List the affected files without writing or rebuilding.
    #[arg(long)]
    dry_run: bool,
    /// Print one JSON object with the affected files.
    #[arg(long)]
    json: bool,
}

/// Scaffold a content type under Page and add its renderer.
#[derive(clap::Parser, Debug)]
#[command(name = "oxleaf:make:content-type")]
pub(crate) struct MakeContentType {
    #[command(flatten)]
    options: Options,
}

/// Scaffold a block in PageBlock and add its renderer.
#[derive(clap::Parser, Debug)]
#[command(name = "oxleaf:make:block")]
pub(crate) struct MakeBlock {
    #[command(flatten)]
    options: Options,
}

impl Command for MakeContentType {
    async fn handle(self, console: &mut Console) -> laravel::Result<u8> {
        run(Kind::ContentType, self.options, console).await
    }
}

impl Command for MakeBlock {
    async fn handle(self, console: &mut Console) -> laravel::Result<u8> {
        run(Kind::Block, self.options, console).await
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    ContentType,
    Block,
}

async fn run(kind: Kind, mut options: Options, console: &mut Console) -> laravel::Result<u8> {
    let config = laravel::config();
    let schema = laravel::resolve::<SchemaDescription>().await?;
    let result = if config.app.env.is_production() {
        Err("Generate the model in a local development checkout, then deploy it.".to_owned())
    } else {
        if options.name.is_none()
            && !options.json
            && console.is_interactive()
            && !console.is_quiet()
            && std::env::var_os("CI").is_none()
        {
            let (question, example) = match kind {
                Kind::ContentType => ("What is the content type called?", "NewsItem"),
                Kind::Block => ("What is the block called?", "PromoCard"),
            };
            options.name = Some(
                console
                    .ask(question)
                    .placeholder(example)
                    .required(true)
                    .validate(|name: &String| handle(name).map(drop))
                    .await?,
            );
        }
        generate(&config.app.base_path, kind, &options, &schema).await
    };
    match result {
        Ok(report) => {
            if options.json {
                let mut output = json!({"dry_run": options.dry_run, "files": report.files});
                if !report.manual_steps.is_empty() {
                    output["manual_steps"] = json!(report.manual_steps);
                }
                console.line(output.to_string());
            } else {
                let action = if options.dry_run {
                    "Would write"
                } else {
                    "Wrote"
                };
                for file in report.files {
                    console.line(format!("{action} {file}"));
                }
                for step in report.manual_steps {
                    console.line(format!("- {step}"));
                }
            }
            Ok(0)
        }
        Err(message) => {
            if options.json {
                console.line(json!({"dry_run": options.dry_run, "error": message}).to_string());
            } else {
                console.error(message);
            }
            Ok(
                if options.name.is_none() && !config.app.env.is_production() {
                    2
                } else {
                    10
                },
            )
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
struct Report {
    files: Vec<String>,
    manual_steps: Vec<String>,
}

async fn generate(
    root: &Path,
    kind: Kind,
    options: &Options,
    schema: &SchemaDescription,
) -> Result<Report, String> {
    let name = options
        .name
        .as_deref()
        .ok_or("Pass a PascalCase name such as NewsItem or PromoCard.")?;
    let handle = handle(name)?;
    if schema.content_type(&handle).is_some()
        || schema.block(&handle).is_some()
        || schema.group(&handle).is_some()
    {
        return Err(format!("The model already defines {handle}."));
    }
    let mut plan = Plan {
        root,
        files: Vec::new(),
    };
    plan.model(kind, name, &handle, options.standalone)?;
    let target = if options.standalone {
        Target::registered(root).await?
    } else {
        Target::standard(root)?
    };
    plan.renderer(kind, name, &handle, target, options.standalone)?;
    let sources = plan.files.len();
    let manual_steps = if options.standalone {
        registration_steps(kind, name, &handle, target)
    } else {
        plan.output(schema::DEFAULT_PATH)?;
        if target != Target::Views {
            plan.output(types::DEFAULT_OUT)?;
        }
        Vec::new()
    };
    if !options.dry_run {
        plan.apply(sources).await?;
    }
    Ok(Report {
        files: plan.files.into_iter().map(|file| file.path).collect(),
        manual_steps,
    })
}

fn handle(name: &str) -> Result<String, String> {
    let handle = name.kebab();
    // The starter uses the snake-case name as a Rust module identifier, too.
    const KEYWORDS: &str = "as break const continue crate else enum extern false fn for if impl in \
        let loop match mod move mut pub ref return self static struct super trait true type unsafe \
        use where while async await dyn abstract become box do final gen macro override priv try \
        typeof unsized virtual yield";
    if KEYWORDS.split_ascii_whitespace().any(|word| word == handle)
        || !name.starts_with(|c: char| c.is_ascii_uppercase())
        || !name.bytes().all(|c| c.is_ascii_alphanumeric())
        || name
            .as_bytes()
            .windows(2)
            .any(|pair| pair.iter().all(u8::is_ascii_uppercase))
        || !crate::site::is_type_handle(&handle)
    {
        return Err(
            "Use a PascalCase name such as NewsItem or SeoCard (handle up to 64 characters)."
                .into(),
        );
    }
    Ok(handle)
}

struct Plan<'a> {
    root: &'a Path,
    files: Vec<Change>,
}

struct Change {
    path: String,
    before: Option<String>,
    after: String,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Target {
    Vue,
    React,
    Views,
}

impl Target {
    fn standard(root: &Path) -> Result<Self, String> {
        let vue = root.join("resources/js/pages/Page.vue").is_file();
        let react = root.join("resources/js/pages/Page.tsx").is_file();
        let views = root.join("resources/views/page.html").is_file();
        match (vue, react, views) {
            (true, false, false) => Ok(Self::Vue),
            (false, true, false) => Ok(Self::React),
            (false, false, true) => Ok(Self::Views),
            _ => Err("Expected one Page.vue, Page.tsx or page.html in the standard layout. Use --standalone for a custom layout.".into()),
        }
    }

    async fn registered(root: &Path) -> Result<Self, String> {
        let delivery = laravel::resolve::<Delivery>()
            .await
            .map_err(|error| error.to_string())?;
        match delivery
            .renderer()
            .and_then(|renderer| Renderer::of(renderer.name()))
        {
            Some(Renderer::Templates) => Ok(Self::Views),
            Some(Renderer::Components) => match frontend(read(root, "package.json")?.as_deref()) {
                Frontend::Vue => Ok(Self::Vue),
                Frontend::React => Ok(Self::React),
                Frontend::Unknown => {
                    Err("Expected exactly one of vue or react in package.json.".into())
                }
            },
            None => Err("Standalone generation requires a built-in renderer.".into()),
        }
    }
}

fn registration_steps(kind: Kind, name: &str, handle: &str, target: Target) -> Vec<String> {
    let module = name.snake();
    let mut steps = vec![format!(
        "In your content module, add `mod {module};` and `pub use {module}::{name};`."
    )];
    match kind {
        Kind::ContentType => {
            steps.push(format!(
                "Register `ox.content_type::<{name}>();` in your site configuration."
            ));
            steps.push(format!(
                "Allow {name} in the parent's children list or assign it to a panel."
            ));
            if target != Target::Views {
                steps.push(format!("Make sure your page resolver loads {name}."));
            }
        }
        Kind::Block => {
            steps.push(format!(
                "Add `{name}({name})` to each BlockSet that should offer it and choose a picker group if needed."
            ));
            if target != Target::Views {
                steps.push(format!(
                    "Map \"{handle}\" to {name} in the client and server block maps."
                ));
            }
        }
    }
    steps.push("Run `cargo run -- oxleaf:schema:snapshot` after registration.".into());
    if target != Target::Views {
        steps.push("Run `cargo run -- oxleaf:types` to update the TypeScript declarations.".into());
    }
    steps
}

impl Plan<'_> {
    fn model(
        &mut self,
        kind: Kind,
        name: &str,
        handle: &str,
        standalone: bool,
    ) -> Result<(), String> {
        let modular = standalone || self.root.join("src/content/mod.rs").is_file();
        let parent = if modular { "super::" } else { "" };
        let label = crate::schema::humanize(handle);
        let plural = label.plural();
        let plural_label = if plural == format!("{label}s") {
            String::new()
        } else {
            format!("#[label_plural(en = \"{plural}\")]\n")
        };
        let declaration = match kind {
            Kind::ContentType if standalone => format!(
                "#[derive(ContentType)]\n{plural_label}pub struct {name} {{\n    #[field(required, max = 120)]\n    pub title: String,\n}}\n"
            ),
            Kind::ContentType if modular => format!(
                r#"#[derive(ContentType)]
{plural_label}#[tabs(content(en = "Content", nl = "Inhoud"), seo(en = "SEO"))]
pub struct {name} {{
    #[field(required, max = 120)]
    #[label(en = "Title", nl = "Titel")]
    pub title: String,
    #[field(max = 80)]
    #[label(en = "Blocks", nl = "Blokken")]
    pub blocks: Blocks<super::PageBlock>,
    #[field(tab = "seo")]
    pub seo: Seo,
}}
"#
            ),
            Kind::ContentType => format!(
                "#[derive(ContentType)]\n{plural_label}pub struct {name} {{\n    #[field(required, max = 120)]\n    pub title: String,\n    pub blocks: Blocks<PageBlock>,\n    pub seo: Seo,\n}}\n"
            ),
            Kind::Block => format!(
                "#[derive(Block)]\n{plural_label}#[block(icon = \"text\")]\npub struct {name} {{\n    #[field(required)]\n    pub body: RichText,\n}}\n"
            ),
        };
        let site = "src/oxleaf.rs";
        if modular {
            let module = name.snake();
            self.create(
                format!("src/content/{module}.rs"),
                format!("use oxleaf::prelude::*;\n\n{declaration}"),
            )?;
            if standalone {
                return Ok(());
            }
            let index = self.edit("src/content/mod.rs")?;
            module_item(index, "mod ", &module, ";")?;
            module_item(index, "pub use ", &module, &format!("::{name};"))?;
        } else {
            self.insert(
                site,
                "use oxleaf::prelude::*;",
                &format!("\n\n{declaration}"),
            )?;
        }
        match kind {
            Kind::ContentType => {
                let page = if modular { "src/content/page.rs" } else { site };
                self.insert(
                    page,
                    "#[content_type(children(Page",
                    &format!(", {parent}{name}"),
                )?;
                let prefix = if modular { "crate::content::" } else { "" };
                self.insert(
                    site,
                    "    ox.content_type::<Page>();",
                    &format!("\n    ox.content_type::<{prefix}{name}>();"),
                )?;
            }
            Kind::Block if modular => {
                let path = "src/content/blocks.rs";
                let source = self.edit(path)?;
                let start = insertion_point(source, path, "pub enum PageBlock {")?;
                let picker = "\n    #[picker(content)]";
                let offset = source[start..]
                    .split_once("\n}")
                    .and_then(|(body, _)| body.find(picker))
                    .ok_or("Expected the content picker of PageBlock in src/content/blocks.rs. Use --standalone to register the files by hand.")?;
                source.insert_str(
                    start + offset,
                    &format!("{picker}\n    {name}(super::{name}),"),
                );
            }
            Kind::Block => self.insert(
                site,
                "pub enum PageBlock {",
                &format!("\n    {name}({name}),"),
            )?,
        }
        Ok(())
    }

    fn renderer(
        &mut self,
        kind: Kind,
        name: &str,
        handle: &str,
        target: Target,
        standalone: bool,
    ) -> Result<(), String> {
        let vue = target == Target::Vue;
        if target == Target::Views {
            let (folder, template) = match kind {
                Kind::ContentType if standalone => ("", include_str!("make/standalone.html")),
                Kind::ContentType => ("", include_str!("../install/scaffold/page.html")),
                Kind::Block => ("blocks/", include_str!("../install/scaffold/text.html")),
            };
            self.create(
                format!("resources/views/{folder}{handle}.html"),
                template.into(),
            )?;
            return Ok(());
        }
        let extension = if vue { "vue" } else { "tsx" };
        let starter = !standalone
            && self
                .root
                .join(format!("resources/js/components/SiteLayout.{extension}"))
                .is_file();
        let (folder, template) = match (kind, vue) {
            (Kind::ContentType, true) if standalone => {
                ("pages", include_str!("make/Standalone.vue"))
            }
            (Kind::ContentType, false) if standalone => {
                ("pages", include_str!("make/Standalone.tsx"))
            }
            (Kind::ContentType, true) if starter => ("pages", include_str!("make/Page.vue")),
            (Kind::ContentType, false) if starter => ("pages", include_str!("make/Page.tsx")),
            (Kind::ContentType, true) => ("pages", include_str!("../install/scaffold/Page.vue")),
            (Kind::ContentType, false) => ("pages", include_str!("../install/scaffold/Page.tsx")),
            (Kind::Block, true) => ("blocks", include_str!("../install/scaffold/Text.vue")),
            (Kind::Block, false) => ("blocks", include_str!("../install/scaffold/Text.tsx")),
        };
        let mut component = template
            .replace("function Page(", &format!("function {name}View("))
            .replace("function Text(", &format!("function {name}View("))
            .replace("<\"page\">", &format!("<\"{handle}\">"))
            .replace("<\"text\">", &format!("<\"{handle}\">"));
        if kind == Kind::Block && !standalone {
            if starter {
                let class = if vue { "class" } else { "className" };
                component = component.replace(" />", &format!(" {class}=\"rich-text\" />"));
            }
            let map = "resources/js/blocks.ts";
            let suffix = if vue { ".vue" } else { "" };
            if !self.root.join("src/content/mod.rs").is_file()
                && read(self.root, map)?.is_none()
                && self
                    .root
                    .join(format!("resources/js/blocks/Text.{extension}"))
                    .is_file()
            {
                self.create(
                    map.into(),
                    format!("import Text from \"./blocks/Text{suffix}\";\n\nexport const blocks = {{\n  text: Text,\n}};\n"),
                )?;
            }
            let source = self.edit(map)?;
            if source.lines().any(|line| {
                let line = line.trim_start();
                line.starts_with(&format!("import {name} "))
                    || line
                        .split_once(':')
                        .is_some_and(|(key, _)| key.trim_end().trim_matches(['"', '\'']) == handle)
            }) {
                return Err(format!("{map} already has a mapping for {handle}."));
            }
            self.insert(
                map,
                "export const blocks = {",
                &format!("\n  \"{handle}\": {name},"),
            )?;
            let source = self.edit(map)?;
            let start = source.find("import ").unwrap_or(0);
            source.insert_str(
                start,
                &format!("import {name} from \"./blocks/{name}{suffix}\";\n"),
            );
        }
        self.create(
            format!("resources/js/{folder}/{name}.{extension}"),
            component,
        )?;
        Ok(())
    }

    fn create(&mut self, path: String, after: String) -> Result<(), String> {
        if read(self.root, &path)?.is_some() {
            return Err(format!("{path} already exists. Choose a different name."));
        }
        self.files.push(Change {
            path,
            before: None,
            after,
        });
        Ok(())
    }

    fn edit(&mut self, path: &str) -> Result<&mut String, String> {
        if let Some(index) = self.files.iter().position(|file| file.path == path) {
            return Ok(&mut self.files[index].after);
        }
        let source = read(self.root, path)?.ok_or_else(|| {
            format!("Missing {path}. Use --standalone to register the files by hand.")
        })?;
        self.files.push(Change {
            path: path.into(),
            before: Some(source.clone()),
            after: source,
        });
        Ok(&mut self.files.last_mut().expect("just pushed").after)
    }

    fn insert(&mut self, path: &str, marker: &str, text: &str) -> Result<(), String> {
        let source = self.edit(path)?;
        let at = insertion_point(source, path, marker)?;
        source.insert_str(at, text);
        Ok(())
    }

    fn output(&mut self, path: &str) -> Result<(), String> {
        let before = read(self.root, path)?;
        if let Some(text) = &before {
            if path == schema::DEFAULT_PATH {
                crate::migrate::Snapshot::from_json(text)
                    .map_err(|error| format!("Cannot read {path}: {error}"))?;
            } else if text.lines().next() != Some(crate::typegen::HEADER) {
                return Err(format!(
                    "{path} is not an oxleaf:types declaration file. Move it before generating."
                ));
            }
        }
        self.files.push(Change {
            path: path.into(),
            before,
            after: String::new(),
        });
        Ok(())
    }

    async fn apply(&mut self, sources: usize) -> Result<(), String> {
        for index in 0..self.files.len() {
            let file = &mut self.files[index];
            let result = if index >= sources {
                file.generate(self.root).await
            } else {
                Ok(())
            };
            if let Err(mut error) = result.and_then(|()| file.write(self.root)) {
                for changed in self.files[..index].iter().rev() {
                    if let Err(problem) = changed.restore(self.root) {
                        error.push_str(&format!("\nCheck {} manually: {problem}", changed.path));
                    }
                }
                return Err(error);
            }
        }
        Ok(())
    }
}

fn insertion_point(source: &str, path: &str, marker: &str) -> Result<usize, String> {
    let mut matches = source.match_indices(marker).filter(|&(at, _)| {
        let rest = &source[at + marker.len()..];
        (at == 0 || source[..at].ends_with('\n'))
            && match marker {
                "#[content_type(children(Page" => rest.starts_with([',', ')']),
                "export const blocks = {" => rest.starts_with(['\r', '\n', '}']),
                _ => rest.is_empty() || rest.starts_with(['\r', '\n']),
            }
    });
    let Some((at, _)) = matches.next().filter(|_| matches.next().is_none()) else {
        return Err(format!(
            "Expected one '{marker}' in {path}. Use --standalone to register the files by hand."
        ));
    };
    Ok(at + marker.len())
}

/// Keep the starter's declarations and re-exports sorted, including multiline exports.
fn module_item(
    source: &mut String,
    prefix: &str,
    module: &str,
    suffix: &str,
) -> Result<(), String> {
    let mut after = None;
    let mut before = None;
    let mut page = false;
    for (at, _) in source.match_indices(prefix) {
        if at != 0 && !source[..at].ends_with('\n') {
            continue;
        }
        let item = &source[at + prefix.len()..];
        let Some((existing, _)) = item.split_once([':', ';']) else {
            continue;
        };
        if existing == module || (existing == "page" && page) {
            return Err(format!(
                "Duplicate module {existing} in src/content/mod.rs."
            ));
        }
        page |= existing == "page";
        if existing > module && before.is_none() {
            before = Some(at);
        }
        after = source[at..].find(';').map(|end| at + end + 1);
    }
    let Some(end) = after.filter(|_| page) else {
        return Err(format!(
            "Expected '{prefix}page' in src/content/mod.rs. Use --standalone to register the files by hand."
        ));
    };
    if let Some(at) = before {
        source.insert_str(at, &format!("{prefix}{module}{suffix}\n"));
    } else {
        source.insert_str(end, &format!("\n{prefix}{module}{suffix}"));
    }
    Ok(())
}

impl Change {
    async fn generate(&mut self, root: &Path) -> Result<(), String> {
        let temporary = format!(".oxleaf-make-{}.tmp", uuid::Uuid::new_v4().simple());
        let target = root.join(&temporary);
        let snapshot = self.path == schema::DEFAULT_PATH;
        let (command, flag) = if snapshot {
            if let Some(before) = &self.before {
                create_new(&target, before).map_err(|error| error.to_string())?;
            }
            ("oxleaf:schema:snapshot", "--path")
        } else {
            ("oxleaf:types", "--out")
        };
        let mut args = vec!["cargo", "run", "--quiet", "--locked"];
        if !cfg!(debug_assertions) {
            args.push("--release");
        }
        args.extend(["--", command, flag, &temporary]);
        // Cargo run exports metadata about the parent package. Passing those variables
        // back into Cargo invalidates dependency build scripts on every invocation.
        let result = Process::new(args)
            .remove_env("CARGO_MANIFEST_DIR")
            .remove_env("CARGO_MANIFEST_PATH")
            .remove_env("CARGO_PKG_NAME")
            .remove_env("CARGO_PKG_VERSION_MAJOR")
            .remove_env("CARGO_PKG_VERSION_MINOR")
            .remove_env("CARGO_PKG_VERSION_PATCH")
            .remove_env("CARGO_PKG_VERSION_PRE")
            .remove_env("OUT_DIR")
            .path(root)
            .timeout(15.minutes())
            .run()
            .await;
        let generated = match result {
            Ok(output) if output.successful() => {
                fs::read_to_string(&target).map_err(|error| format!("{command}: {error}"))
            }
            Ok(output) => Err(format!(
                "{command} failed.\n{}{}",
                output.output(),
                output.error_output()
            )),
            Err(error) => Err(format!("Cannot run {command}: {error}")),
        };
        let _ = fs::remove_file(target);
        self.after = generated?;
        Ok(())
    }

    fn write(&self, root: &Path) -> Result<(), String> {
        if read(root, &self.path)? != self.before {
            return Err(format!("{} changed during generation.", self.path));
        }
        let path = root.join(&self.path);
        if self.before.is_some() {
            schema::write(&path, &self.after)
        } else {
            create_new(&path, &self.after)
        }
        .map_err(|error| format!("Cannot write {}: {error}", self.path))
    }

    fn restore(&self, root: &Path) -> Result<(), String> {
        if read(root, &self.path)?.as_ref() != Some(&self.after) {
            return Err("file changed while rebuilding".into());
        }
        let path = root.join(&self.path);
        match &self.before {
            Some(original) => schema::write(&path, original),
            None => fs::remove_file(path),
        }
        .map_err(|error| error.to_string())
    }
}

fn read(root: &Path, path: &str) -> Result<Option<String>, String> {
    let file = root.join(path);
    if file
        .ancestors()
        .take_while(|p| *p != root)
        .any(Path::is_symlink)
    {
        return Err(format!("Refusing to edit a symbolic link at {path}."));
    }
    match fs::read_to_string(file) {
        Ok(source) => Ok(Some(source)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(format!("Cannot read {path}: {error}")),
    }
}

fn create_new(path: &Path, content: &str) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let mut file = fs::File::create_new(path)?;
    file.write_all(content.as_bytes()).inspect_err(|_| {
        let _ = fs::remove_file(path);
    })
}

#[cfg(all(test, feature = "testing"))]
mod tests {
    use super::*;
    use crate::testing::{Fixture, TestApp};
    use laravel::process::{self, Invocation};

    fn put(root: &Path, path: &str, text: &str) {
        create_new(&root.join(path), text).expect("fixture file");
    }

    const BLOCKS: &str = "pub enum PageBlock {\n    #[picker(layout)]\n    Hero(Hero),\n    #[picker(content)]\n    Text(Text),\n}\n";

    fn starter(root: &Path) {
        put(
            root,
            "src/content/mod.rs",
            "mod page;\npub use page::Page;\n",
        );
        put(
            root,
            "src/content/page.rs",
            "#[content_type(children(Page))]\npub struct Page;\n",
        );
        put(root, "src/content/blocks.rs", BLOCKS);
        put(root, "src/oxleaf.rs", "    ox.content_type::<Page>();\n");
        put(root, "resources/js/pages/Page.vue", "<template />");
        put(
            root,
            "resources/js/blocks.ts",
            "export const blocks = {};\n",
        );
    }

    fn options(name: &str, dry_run: bool) -> Options {
        Options {
            name: Some(name.into()),
            dry_run,
            standalone: false,
            json: true,
        }
    }

    fn generated(command: &Invocation) -> process::FakeResult {
        let path = command
            .path()
            .join(command.arguments().last().expect("path"));
        assert!(!command.command().contains("accept-breaking"));
        fs::write(path, "regenerated").expect("fake output");
        process::result()
    }

    #[test]
    fn only_unambiguous_names_can_form_paths() {
        for name in [
            "",
            "/",
            "../Bad",
            "A::B",
            "Self",
            "Mod",
            "Type",
            "Super",
            "3rd",
            "bad",
            "Foo-Bar",
            "HTTPServer",
            "Foo Bar",
        ] {
            assert!(handle(name).is_err(), "{name}");
        }
        assert_eq!(handle("NewsItem").as_deref(), Ok("news-item"));
        assert_eq!(handle("H2Block").as_deref(), Ok("h2-block"));
    }

    #[test]
    fn additions_keep_rustfmt_order_and_reject_ambiguous_layouts() {
        let mut source =
            "mod page;\n\npub use page::Page;\npub use settings::{\n    Settings,\n};\n".to_owned();
        module_item(&mut source, "mod ", "news_item", ";").unwrap();
        module_item(&mut source, "mod ", "promo_card", ";").unwrap();
        module_item(&mut source, "pub use ", "video", "::Video;").unwrap();
        assert_eq!(
            source,
            "mod news_item;\nmod page;\nmod promo_card;\n\npub use page::Page;\npub use settings::{\n    Settings,\n};\npub use video::Video;\n"
        );
        assert!(module_item(&mut source, "mod ", "promo_card", ";").is_err());
        assert!(module_item(&mut "// mod page;".into(), "mod ", "video", ";").is_err());
    }

    #[laravel::test]
    async fn a_custom_model_or_block_map_does_not_get_overwritten() {
        let app = TestApp::fixture(Fixture::Ux).await;
        let root = app.asset_root();
        starter(root);
        let schema = app.resolve::<SchemaDescription>();
        let page = "// #[content_type(children(Page))]\n#[content_type(children(PageGroup))]\n";
        fs::write(root.join("src/content/page.rs"), page).unwrap();
        let map = "export const blocks = {\n  'promo-card': HandWritten,\n};\n";
        fs::write(root.join("resources/js/blocks.ts"), map).unwrap();
        app.scope(async || {
            let processes = process::fake().prevent_stray_processes();
            for kind in [Kind::ContentType, Kind::Block] {
                let error = generate(root, kind, &options("PromoCard", false), &schema)
                    .await
                    .expect_err("custom wiring");
                assert!(
                    error.contains("page.rs") || error.contains("blocks.ts"),
                    "{error}"
                );
            }
            assert!(!root.join("src/content/promo_card.rs").exists());
            assert_eq!(
                read(root, "src/content/page.rs").unwrap().as_deref(),
                Some(page)
            );
            assert_eq!(
                read(root, "resources/js/blocks.ts").unwrap().as_deref(),
                Some(map)
            );
            processes.assert_nothing_ran();
        })
        .await;
    }

    #[laravel::test]
    async fn preview_matches_the_written_files_and_never_touches_a_source_collision() {
        let app = TestApp::fixture(Fixture::Ux).await;
        let root = app.asset_root();
        starter(root);
        let schema = app.resolve::<SchemaDescription>();
        app.scope(async || {
            let processes = process::fake()
                .with("cargo *", generated)
                .prevent_stray_processes();
            let report = generate(root, Kind::ContentType, &options("NewsItem", true), &schema)
                .await
                .expect("preview");
            assert!(
                report
                    .files
                    .iter()
                    .any(|path| path == "resources/js/pages/NewsItem.vue")
            );
            assert!(!root.join("src/content/news_item.rs").exists());
            processes.assert_nothing_ran();
            let applied = generate(
                root,
                Kind::ContentType,
                &options("NewsItem", false),
                &schema,
            )
            .await
            .expect("apply");
            assert_eq!(report, applied);
            assert!(
                read(root, "src/content/page.rs")
                    .unwrap()
                    .unwrap()
                    .contains("children(Page, super::NewsItem)")
            );
            assert!(
                read(root, "src/oxleaf.rs")
                    .unwrap()
                    .unwrap()
                    .contains("content_type::<crate::content::NewsItem>")
            );
            assert!(
                read(root, "resources/js/pages/NewsItem.vue")
                    .unwrap()
                    .unwrap()
                    .contains("useLeaf<\"news-item\">")
            );
            assert_eq!(
                read(root, types::DEFAULT_OUT).unwrap().as_deref(),
                Some("regenerated")
            );
            let duplicate = generate(
                root,
                Kind::ContentType,
                &options("NewsItem", false),
                &schema,
            )
            .await
            .expect_err("duplicate");
            assert!(duplicate.contains("already exists"));
            let model = generate(root, Kind::Block, &options("Article", false), &schema)
                .await
                .expect_err("existing handle");
            assert!(model.contains("already defines"));
            assert_eq!(processes.ran().len(), 2);
        })
        .await;
    }

    #[laravel::test]
    async fn failed_type_generation_restores_sources_and_snapshot() {
        let app = TestApp::fixture(Fixture::Ux).await;
        let root = app.asset_root();
        starter(root);
        let schema = app.resolve::<SchemaDescription>();
        app.scope(async || {
            let processes = process::fake()
                .with("cargo *oxleaf:schema:snapshot *", generated)
                .with(
                    "cargo *oxleaf:types *",
                    process::result().exit_code(1).error_output("test error"),
                )
                .prevent_stray_processes();
            let error = generate(root, Kind::Block, &options("PromoCard", false), &schema)
                .await
                .expect_err("failed rebuild");
            assert!(error.contains("test error"), "{error}");
            assert_eq!(
                read(root, "src/content/blocks.rs").unwrap().as_deref(),
                Some(BLOCKS)
            );
            assert_eq!(
                read(root, "resources/js/blocks.ts").unwrap().as_deref(),
                Some("export const blocks = {};\n")
            );
            for path in [
                "src/content/promo_card.rs",
                "resources/js/blocks/PromoCard.vue",
                schema::DEFAULT_PATH,
                types::DEFAULT_OUT,
            ] {
                assert!(!root.join(path).exists(), "{path}");
            }
            assert_eq!(processes.ran().len(), 2);
        })
        .await;
    }

    #[laravel::test]
    async fn a_bare_install_gets_a_map_with_the_original_and_generated_blocks() {
        let app = TestApp::fixture(Fixture::Ux).await;
        let schema = app.resolve::<SchemaDescription>();
        app.scope(async || {
            let _processes = process::fake()
                .with("cargo *", generated)
                .prevent_stray_processes();
            for (extension, suffix) in [("vue", ".vue"), ("tsx", "")] {
                let root = &app.asset_root().join(extension);
                put(
                    root,
                    "src/oxleaf.rs",
                    crate::render::scaffold::COMPONENTS.registration,
                );
                put(root, &format!("resources/js/pages/Page.{extension}"), "");
                put(root, &format!("resources/js/blocks/Text.{extension}"), "");
                let report = generate(root, Kind::Block, &options("EventSummary", false), &schema)
                    .await
                    .expect("block");
                assert!(report.files.contains(&"resources/js/blocks.ts".into()));
                let map = read(root, "resources/js/blocks.ts").unwrap().unwrap();
                for component in ["Text", "EventSummary"] {
                    assert!(
                        map.contains(&format!("from \"./blocks/{component}{suffix}\"")),
                        "{map}"
                    );
                }
                assert!(map.contains("text: Text"), "{map}");
                assert!(map.contains("\"event-summary\": EventSummary"), "{map}");
                let model = read(root, "src/oxleaf.rs").unwrap().unwrap();
                assert!(
                    model.contains("#[label_plural(en = \"Event summaries\")]"),
                    "{model}"
                );
            }
        })
        .await;
    }

    #[laravel::test]
    async fn generated_react_functions_do_not_shadow_imported_components() {
        let app = TestApp::fixture(Fixture::Ux).await;
        let root = app.asset_root();
        put(root, "resources/js/pages/Page.tsx", "");
        put(root, "resources/js/components/SiteLayout.tsx", "");
        put(
            root,
            "resources/js/blocks.ts",
            "export const blocks = {};\n",
        );
        for (kind, name) in [
            (Kind::ContentType, "SiteLayout"),
            (Kind::ContentType, "OxleafBlocks"),
            (Kind::Block, "RichText"),
        ] {
            let mut plan = Plan {
                root,
                files: Vec::new(),
            };
            plan.renderer(kind, name, &handle(name).unwrap(), Target::React, false)
                .unwrap();
            let component = &plan.files.last().unwrap().after;
            assert!(
                !component.contains(&format!("function {name}(")),
                "{component}"
            );
        }
    }

    #[laravel::test]
    async fn installed_templates_get_an_inline_model_without_typescript() {
        let app = TestApp::fixture(Fixture::Ux).await;
        let root = app.asset_root();
        put(
            root,
            "src/oxleaf.rs",
            crate::render::scaffold::TEMPLATES.registration,
        );
        put(root, "resources/views/page.html", "");
        let schema = app.resolve::<SchemaDescription>();
        app.scope(async || {
            let processes = process::fake()
                .with("cargo *", generated)
                .prevent_stray_processes();
            let report = generate(root, Kind::Block, &options("PromoCard", false), &schema)
                .await
                .expect("block");
            assert!(
                report
                    .files
                    .contains(&"resources/views/blocks/promo-card.html".into())
            );
            assert!(!report.files.contains(&types::DEFAULT_OUT.into()));
            let registration = read(root, "src/oxleaf.rs").unwrap().unwrap();
            assert!(registration.contains("PromoCard(PromoCard)"));
            assert!(registration.contains("pub struct PromoCard"));
            assert_eq!(processes.ran().len(), 1);
        })
        .await;
    }
}
