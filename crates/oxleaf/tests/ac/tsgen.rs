//! TSGEN: the TypeScript declarations of `oxleaf::typegen` and the command `oxleaf:types`.
//!
//! The tests whose names start with `ac_` are the checks of their ACs; the others check what the
//! ACs stand on and carry no AC ID. `generate(Kitchen)` is `generate` with the description of
//! `Kitchen`, the sites `main-en` and `main-nl` and the transforms `card` and `wide`. The checks of
//! the command run the `starter` binary through `TestApp::bin`, which the gate `build` builds, in
//! an empty directory below the app's own directory under `target/`.

use std::path::Path;

use oxleaf::Oxleaf;
use oxleaf::schema::SchemaDescription;
use oxleaf::site::SiteRegistry;
use oxleaf::testing::{CommandOutput, Fixture, TestApp};
use oxleaf::typegen::{TransformHandles, TypegenInput, generate};

use crate::schemas::{describe, kitchen, recursive, rich, titled};

/// `generate` over the description of a test schema with the given sites and transforms.
async fn generate_for(configure: fn(&mut Oxleaf), sites: &[&str], transforms: &[&str]) -> String {
    let schema = describe(configure).await;
    let sites: Vec<String> = sites.iter().map(|site| (*site).to_owned()).collect();
    let transforms: Vec<String> = transforms.iter().map(|t| (*t).to_owned()).collect();
    generate(&TypegenInput {
        schema: &schema,
        sites: &sites,
        transforms: &transforms,
    })
}

/// `generate(Kitchen)`.
async fn kitchen_file() -> String {
    generate_for(
        kitchen::configure,
        &["main-en", "main-nl"],
        &["card", "wide"],
    )
    .await
}

/// What `generate` returns for an app's own description, sites and transforms.
fn generate_for_app(app: &TestApp) -> String {
    let schema = app.resolve::<SchemaDescription>();
    let sites: Vec<String> = app
        .resolve::<SiteRegistry>()
        .sites()
        .map(|site| site.handle().to_owned())
        .collect();
    let transforms = app.resolve::<TransformHandles>();
    generate(&TypegenInput {
        schema: &schema,
        sites: &sites,
        transforms: transforms.handles(),
    })
}

/// The declaration that starts with the line `first`, up to and including its closing line.
fn declaration<'a>(file: &'a str, first: &str) -> &'a str {
    let start = file
        .find(&format!("\n{first}\n"))
        .unwrap_or_else(|| panic!("no declaration {first:?} in:\n{file}"))
        + 1;
    let end = file[start..].find("\n}\n").expect("a closing line") + start + 2;
    &file[start..end]
}

/// The names in a directory, sorted.
fn entries(directory: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(directory)
        .expect("listed")
        .map(|entry| {
            entry
                .expect("an entry")
                .file_name()
                .to_string_lossy()
                .into_owned()
        })
        .collect();
    names.sort();
    names
}

/// `starter oxleaf:types <args>` in the working directory `work`.
async fn types(app: &TestApp, work: &Path, args: &[&str]) -> CommandOutput {
    let mut all = vec!["oxleaf:types"];
    all.extend_from_slice(args);
    app.bin("starter").current_dir(work).args(&all).run().await
}

/// An empty working directory below the app's own directory.
fn empty_directory(app: &TestApp) -> std::path::PathBuf {
    let work = app.asset_root().join("work");
    std::fs::create_dir_all(&work).expect("created");
    assert_eq!(entries(&work), Vec::<String>::new());
    work
}

/// The member lines of a declaration, between its first line and its closing `}`.
fn members<'a>(file: &'a str, first: &str) -> Vec<&'a str> {
    let block = declaration(file, first);
    let lines: Vec<&str> = block.lines().collect();
    lines[1..lines.len() - 1].to_vec()
}

#[laravel::test]
async fn ac_tsgen_01_kitchen_fields_have_one_member_per_field_in_order() {
    let file = kitchen_file().await;

    assert_eq!(
        members(&file, "export interface KitchenFields {"),
        [
            "  title: string;",
            "  notes: string;",
            "  minutes: number | null;",
            "  stars: number;",
            "  ratio: number | null;",
            "  flag: boolean;",
            "  starts_at: string | null;",
            "  day: string | null;",
            "  contact: string | null;",
            "  mode: \"fast\" | \"slow\";",
            "  level: \"low\" | \"high\" | null;",
            "  tags: Array<\"red\" | \"green\" | \"blue\">;",
            "  owner: LeafRef<\"person\"> | null;",
            "  friends: Array<LeafRef<\"person\">>;",
            "  any: LeafRef<\"kitchen\" | \"person\"> | null;",
            "  cover: AssetRef | null;",
            "  gallery: Array<AssetRef>;",
            "  cta: LinkValue | null;",
            "  link: LinkValue | null;",
            "  body: RichTextDoc | null;",
            "  blocks: Array<BlockOf<\"note\"> | BlockOf<\"box\">>;",
            "  meta: MetaGroup;",
            "  rows: Array<{ _uid: string } & RowGroup>;",
        ],
        "{file}"
    );
}

#[laravel::test]
async fn ac_tsgen_02_the_other_declarations_carry_their_members() {
    let file = kitchen_file().await;

    let cases: [(&str, &[&str]); 5] = [
        (
            "export interface PersonFields {",
            &["  title: string;", "  bio: string;"],
        ),
        (
            "export interface BoxBlock {",
            &["  items: Array<BlockOf<\"note\">>;"],
        ),
        (
            "export interface NoteBlock {",
            &["  text: string;", "  see: LeafRef<\"kitchen\"> | null;"],
        ),
        (
            "export interface MetaGroup {",
            &["  keywords: string;", "  score: number | null;"],
        ),
        (
            "export interface RowGroup {",
            &[
                "  name: string;",
                "  amount: number | null;",
                "  doc: AssetRef | null;",
            ],
        ),
    ];
    for (first, expected) in cases {
        let found = members(&file, first);
        for member in expected {
            assert!(found.contains(member), "{first} lacks {member}:\n{file}");
        }
    }
}

#[laravel::test]
async fn ac_tsgen_03_the_file_ends_with_the_register_augmentation() {
    let file = kitchen_file().await;

    assert!(
        file.ends_with(
            "\ndeclare module \"@oxleaf/core\" {\n  interface Register {\n    \
             contentTypes: { kitchen: KitchenFields; person: PersonFields };\n    \
             blocks: { box: BoxBlock; note: NoteBlock };\n    \
             sites: \"main-en\" | \"main-nl\";\n    \
             transforms: \"card\" | \"wide\";\n  }\n}\n"
        ),
        "{file}"
    );
    assert!(!file.ends_with("\n\n"), "{file}");
}

#[laravel::test]
async fn ac_tsgen_04_empty_unions_are_never_and_an_empty_map_is_braces() {
    let file = generate_for(titled::configure, &[], &[]).await;

    let lines: Vec<&str> = file.lines().collect();
    assert!(lines.contains(&"    sites: never;"), "{file}");
    assert!(lines.contains(&"    transforms: never;"), "{file}");
    assert!(lines.contains(&"    blocks: {};"), "{file}");
    assert!(
        !lines.iter().any(|line| line.starts_with("import")),
        "{file}"
    );
}

#[laravel::test]
async fn ac_tsgen_05_each_rich_text_field_has_a_nodes_and_a_marks_alias() {
    let kitchen = kitchen_file().await;
    let rich = generate_for(rich::configure, &["main-en", "main-nl"], &[]).await;

    let kitchen_lines: Vec<&str> = kitchen.lines().collect();
    assert!(
        kitchen_lines.contains(
            &"export type KitchenFieldsBodyNodes = \"paragraph\" | \"heading\" | \"bulletList\" | \
              \"orderedList\" | \"listItem\" | \"blockquote\" | \"hardBreak\";"
        ),
        "{kitchen}"
    );
    assert!(
        kitchen_lines
            .contains(&"export type KitchenFieldsBodyMarks = \"link\" | \"bold\" | \"italic\";"),
        "{kitchen}"
    );
    let rich_lines: Vec<&str> = rich.lines().collect();
    assert!(
        rich_lines.contains(&"export type RichFieldsBareNodes = \"paragraph\";"),
        "{rich}"
    );
    assert!(
        rich_lines.contains(&"export type RichFieldsBareMarks = never;"),
        "{rich}"
    );
}

#[laravel::test]
async fn ac_tsgen_06_the_file_starts_with_the_header_and_the_import_line() {
    let file = kitchen_file().await;

    let mut lines = file.lines();
    assert_eq!(
        lines.next(),
        Some("// Generated by oxleaf:types. Do not edit.")
    );
    assert_eq!(
        lines.next(),
        Some(
            "import type { AssetRef, BlockOf, LeafRef, LinkValue, RichTextDoc } from \
             \"@oxleaf/core\";"
        )
    );
}

#[laravel::test]
async fn ac_tsgen_07_the_output_is_byte_identical_and_in_declaration_order() {
    let first = kitchen_file().await;
    let second = generate_for(
        kitchen::configure,
        &["main-en", "main-nl"],
        &["card", "wide"],
    )
    .await;

    assert_eq!(first.as_bytes(), second.as_bytes());
    let positions: Vec<usize> = [
        "KitchenFields",
        "PersonFields",
        "BoxBlock",
        "NoteBlock",
        "MetaGroup",
        "RowGroup",
    ]
    .iter()
    .map(|name| {
        first
            .find(&format!("\nexport interface {name} {{"))
            .unwrap_or_else(|| panic!("no interface {name} in:\n{first}"))
    })
    .collect();
    assert!(
        positions.windows(2).all(|pair| pair[0] < pair[1]),
        "{positions:?}\n{first}"
    );
}

#[laravel::test]
async fn ac_tsgen_08_a_handle_with_a_dash_is_pascal_cased_and_quoted_as_a_key() {
    let file = generate_for(titled::configure, &["main-en", "main-nl"], &[]).await;

    let lines: Vec<&str> = file.lines().collect();
    assert!(
        lines.contains(&"export interface AudioBookFields {"),
        "{file}"
    );
    assert!(
        lines.contains(&"    contentTypes: { \"audio-book\": AudioBookFields; book: BookFields };"),
        "{file}"
    );
}

#[laravel::test]
async fn ac_tsgen_09_the_ux_fixture_file_names_its_models_sites_and_transforms() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let file = generate_for_app(&app);

    let lines: Vec<&str> = file.lines().collect();
    for expected in [
        "  category: LeafRef<\"category\"> | null;",
        "  format: \"standard\" | \"longread\" | \"video\";",
        "  related: Array<LeafRef<\"article\">>;",
        "  blocks: Array<BlockOf<\"hero\"> | BlockOf<\"columns\"> | BlockOf<\"text\"> | \
         BlockOf<\"quote\"> | BlockOf<\"cta\"> | BlockOf<\"image\"> | BlockOf<\"gallery\">>;",
        "  items: Array<{ _uid: string } & MenuItemGroup>;",
        "    sites: \"demo-en\" | \"demo-nl\" | \"brand-b-en\";",
        "    transforms: \"card\" | \"square\" | \"wide\";",
    ] {
        assert!(
            lines.contains(&expected),
            "no line {expected:?} in:\n{file}"
        );
    }
    let menu = members(&file, "export interface MenuFields {");
    let title = menu.iter().position(|line| *line == "  title: string;");
    let items = menu.iter().position(|line| line.starts_with("  items: "));
    assert!(
        title.is_some() && items.is_some() && title < items,
        "{menu:?}"
    );
}

#[laravel::test]
async fn ac_tsgen_10_the_starter_writes_the_file_at_the_default_path() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let work = empty_directory(&app);

    let output = app
        .bin("starter")
        .current_dir(&work)
        .args(&["oxleaf:types"])
        .run()
        .await;

    assert_eq!(output.exit_code, 0, "{output:?}");
    assert_eq!(
        output.stdout, "Wrote resources/js/types/oxleaf.d.ts.\n",
        "{output:?}"
    );
    let written = std::fs::read_to_string(work.join("resources/js/types/oxleaf.d.ts"))
        .expect("the file exists");
    let expected = generate_for_app(&app);
    assert!(
        expected.contains("export interface ArticleFields {"),
        "{expected}"
    );
    assert_eq!(written, expected);
}

#[laravel::test]
async fn ac_tsgen_11_check_reports_up_to_date_or_out_of_date_and_writes_nothing() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let work = empty_directory(&app);
    let written = types(&app, &work, &["--out", "t"]).await;
    assert_eq!(written.exit_code, 0, "{written:?}");
    let t = work.join("t");
    let generated = std::fs::read(&t).expect("t exists");
    let modified = |path: &Path| std::fs::metadata(path).expect("metadata").modified().ok();

    let before = modified(&t);
    let current = types(&app, &work, &["--out", "t", "--check"]).await;
    let after_current = std::fs::read(&t).expect("t exists");
    let unchanged_time = modified(&t) == before;

    let mut changed = generated.clone();
    changed.push(b' ');
    std::fs::write(&t, &changed).expect("appended");
    let changed_before = modified(&t);
    let stale = types(&app, &work, &["--out", "t", "--check"]).await;
    let after_stale = std::fs::read(&t).expect("t exists");
    let stale_time = modified(&t) == changed_before;

    let missing = types(&app, &work, &["--out", "none/oxleaf.d.ts", "--check"]).await;

    assert_eq!(current.exit_code, 0, "{current:?}");
    assert_eq!(current.stdout, "Up to date.\n", "{current:?}");
    assert_eq!(after_current, generated);
    assert!(unchanged_time);
    assert_eq!(stale.exit_code, 10, "{stale:?}");
    assert_eq!(stale.stdout, "Out of date: t\n", "{stale:?}");
    assert_eq!(after_stale, changed);
    assert!(stale_time);
    assert_eq!(missing.exit_code, 10, "{missing:?}");
    assert_eq!(
        missing.stdout, "Out of date: none/oxleaf.d.ts\n",
        "{missing:?}"
    );
    assert_eq!(entries(&work), ["t"]);
}

#[laravel::test]
async fn ac_tsgen_13_a_recursive_block_is_generated_once() {
    let file = generate_for(recursive::configure, &["main-en", "main-nl"], &[]).await;

    assert_eq!(
        file.matches("\nexport interface SectionBlock {\n").count(),
        1,
        "{file}"
    );
    let member = "  children: Array<BlockOf<\"section\"> | BlockOf<\"note\">>;";
    assert!(
        declaration(&file, "export interface SectionBlock {")
            .lines()
            .any(|line| line == member),
        "{file}"
    );
    assert_eq!(
        file.lines().filter(|line| *line == member).count(),
        1,
        "{file}"
    );
}

#[laravel::test]
async fn a_file_without_imports_has_the_header_a_blank_line_and_the_declarations() {
    let file = generate_for(titled::configure, &[], &[]).await;

    assert_eq!(
        file,
        "// Generated by oxleaf:types. Do not edit.\n\
         \n\
         export interface AudioBookFields {\n  title: string;\n  minutes: number | null;\n}\n\
         \n\
         export interface BookFields {\n  name: string;\n  subtitle: string;\n}\n\
         \n\
         declare module \"@oxleaf/core\" {\n  interface Register {\n    \
         contentTypes: { \"audio-book\": AudioBookFields; book: BookFields };\n    \
         blocks: {};\n    sites: never;\n    transforms: never;\n  }\n}\n"
    );
}

#[laravel::test]
async fn the_aliases_follow_their_interface_in_field_order() {
    let file = generate_for(rich::configure, &["main-en", "main-nl"], &[]).await;

    let interface = declaration(&file, "export interface RichFields {");
    let after = &file[file.find(interface).expect("found") + interface.len()..];
    let aliases: Vec<&str> = after
        .lines()
        .filter(|line| line.starts_with("export type RichFields"))
        .map(|line| line.split(' ').nth(2).expect("a name"))
        .collect();
    assert_eq!(
        aliases,
        [
            "RichFieldsBasicNodes",
            "RichFieldsBasicMarks",
            "RichFieldsFullNodes",
            "RichFieldsFullMarks",
            "RichFieldsBareNodes",
            "RichFieldsBareMarks",
            "RichFieldsMailOnlyNodes",
            "RichFieldsMailOnlyMarks",
            "RichFieldsMustNodes",
            "RichFieldsMustMarks",
        ]
    );
    assert!(
        after.starts_with("\n\nexport type RichFieldsBasicNodes = "),
        "{file}"
    );
}

#[laravel::test]
async fn the_command_creates_the_directories_of_its_out_path() {
    let app = TestApp::builder()
        .configure(titled::configure)
        .build()
        .await;
    let out = app.asset_root().join("nested/deeper/types.d.ts");
    let out_text = out.to_string_lossy().into_owned();

    let output = app.command(&["oxleaf:types", "--out", &out_text]).await;

    assert_eq!(output.exit_code, 0, "{output:?}");
    assert_eq!(output.stdout, format!("Wrote {out_text}.\n"), "{output:?}");
    assert_eq!(
        std::fs::read_to_string(&out).expect("written"),
        generate_for_app(&app)
    );
}

#[laravel::test]
async fn ac_tsgen_14_a_full_relation_is_typed_with_its_full_form() {
    let file = generate_for(crate::schemas::faq::configure, &["help-en"], &[]).await;

    assert_eq!(
        members(&file, "export interface PageFields {"),
        [
            "  title: string;",
            "  faq: Array<FullLeafRef<\"question\">>;",
            "  related: Array<LeafRef<\"question\">>;",
            "  blocks: Array<BlockOf<\"faq-list\">>;",
        ]
    );
    assert!(
        file.contains(
            "import type { BlockOf, FullLeafRef, LeafRef, RichTextDoc } from \"@oxleaf/core\";"
        ),
        "{file}"
    );
}

#[laravel::test]
async fn ac_tsgen_15_an_embed_field_is_typed_as_an_embed_value() {
    let file = generate_for(
        crate::schemas::media::configure,
        &["main-en", "main-nl"],
        &[],
    )
    .await;

    assert_eq!(
        members(&file, "export interface EpisodeFields {"),
        [
            "  title: string;",
            "  video: EmbedValue | null;",
            "  extra: EmbedValue | null;"
        ]
    );
    assert!(
        file.contains("import type { EmbedValue } from \"@oxleaf/core\";"),
        "{file}"
    );
}
