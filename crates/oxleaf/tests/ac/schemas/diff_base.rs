//! The schema `DiffBase`, the content migrations `C1` and `C2` and the variants of the schema diff's
//! checks.
//!
//! `DiffBase` registers `Post` and `Person`, with the default site group `main` and the role
//! `admin`. A variant is a module with a `configure` of its own: `DiffBase` with exactly the one
//! change its name says, and nothing else changed. A variant declares the types it changes and
//! takes the others from `DiffBase`.

use oxleaf::migrate::{ContentMigration, MigrationPlan};
use oxleaf::prelude::*;

#[derive(ContentType)]
#[content_type(children(Post))]
pub struct Post {
    #[field(required, max = 120)]
    pub title: String,
    #[field(multiline, max = 300)]
    pub summary: String,
    #[field(default = Format::Standard)]
    pub format: Format,
    #[field(min = 1, max = 5)]
    pub rating: Option<i64>,
    pub author: Option<Rel<Person>>,
    #[field(accept(image))]
    pub cover: Option<AssetId>,
    pub body: RichText,
    #[field(max = 10)]
    pub blocks: Blocks<PostBlock>,
}

#[derive(ContentType)]
#[content_type(non_routable)]
pub struct Person {
    pub bio: String,
}

#[derive(Options, Debug)]
pub enum Format {
    Standard,
    Longread,
    Video,
}

#[derive(Block)]
pub struct Quote {
    #[field(max = 280)]
    pub quote: String,
}

#[derive(Block)]
pub struct Cta {
    pub label: String,
    pub link: Option<Link>,
}

#[derive(BlockSet)]
pub enum PostBlock {
    Quote(Quote),
    Cta(Cta),
}

/// `DiffBase`: `Post` and `Person` in the group `main`.
pub fn configure(ox: &mut Oxleaf) {
    configure_types(ox);
    super::main_group(ox);
}

/// `DiffBase`'s content types, without a site group.
fn configure_types(ox: &mut Oxleaf) {
    ox.content_type::<Post>();
    ox.content_type::<Person>();
}

/// A content migration that covers the removal of `post.summary` and rewrites nothing.
#[derive(Default)]
pub struct C1;

impl ContentMigration for C1 {
    const ID: &'static str = "2026_02_01_000000_drop_summary";
    const COVERS: &'static [&'static str] = &["content-type.post.field.summary.removed"];
    fn up(&self, _: &mut MigrationPlan) {}
}

/// A content migration that covers every change of the content type `post` and rewrites nothing.
#[derive(Default)]
pub struct C2;

impl ContentMigration for C2 {
    const ID: &'static str = "2026_02_02_000000_rework_posts";
    const COVERS: &'static [&'static str] = &["content-type.post.*"];
    fn up(&self, _: &mut MigrationPlan) {}
}

/// Registers a variant's `Post` with `DiffBase`'s `Person` in the group `main`.
fn with_person<T: ContentType>(ox: &mut Oxleaf) {
    ox.content_type::<T>();
    ox.content_type::<Person>();
    super::main_group(ox);
}

/// The variant "`summary` removed".
pub mod summary_removed {
    use oxleaf::prelude::*;

    use super::{Format, Person, PostBlock};

    #[derive(ContentType)]
    #[content_type(children(Post))]
    pub struct Post {
        #[field(required, max = 120)]
        pub title: String,
        #[field(default = Format::Standard)]
        pub format: Format,
        #[field(min = 1, max = 5)]
        pub rating: Option<i64>,
        pub author: Option<Rel<Person>>,
        #[field(accept(image))]
        pub cover: Option<AssetId>,
        pub body: RichText,
        #[field(max = 10)]
        pub blocks: Blocks<PostBlock>,
    }

    pub fn configure(ox: &mut Oxleaf) {
        super::with_person::<Post>(ox);
    }
}

/// The variant "`subtitle: String` added".
pub mod subtitle_added {
    use oxleaf::prelude::*;

    use super::{Format, Person, PostBlock};

    #[derive(ContentType)]
    #[content_type(children(Post))]
    pub struct Post {
        #[field(required, max = 120)]
        pub title: String,
        pub subtitle: String,
        #[field(multiline, max = 300)]
        pub summary: String,
        #[field(default = Format::Standard)]
        pub format: Format,
        #[field(min = 1, max = 5)]
        pub rating: Option<i64>,
        pub author: Option<Rel<Person>>,
        #[field(accept(image))]
        pub cover: Option<AssetId>,
        pub body: RichText,
        #[field(max = 10)]
        pub blocks: Blocks<PostBlock>,
    }

    pub fn configure(ox: &mut Oxleaf) {
        super::with_person::<Post>(ox);
    }
}

/// The variant "`summary` renamed to `intro`".
pub mod summary_renamed {
    use oxleaf::prelude::*;

    use super::{Format, Person, PostBlock};

    #[derive(ContentType)]
    #[content_type(children(Post))]
    pub struct Post {
        #[field(required, max = 120)]
        pub title: String,
        #[field(multiline, max = 300)]
        pub intro: String,
        #[field(default = Format::Standard)]
        pub format: Format,
        #[field(min = 1, max = 5)]
        pub rating: Option<i64>,
        pub author: Option<Rel<Person>>,
        #[field(accept(image))]
        pub cover: Option<AssetId>,
        pub body: RichText,
        #[field(max = 10)]
        pub blocks: Blocks<PostBlock>,
    }

    pub fn configure(ox: &mut Oxleaf) {
        super::with_person::<Post>(ox);
    }
}

/// The variant "`rating` declared as `String`".
pub mod rating_string {
    use oxleaf::prelude::*;

    use super::{Format, Person, PostBlock};

    #[derive(ContentType)]
    #[content_type(children(Post))]
    pub struct Post {
        #[field(required, max = 120)]
        pub title: String,
        #[field(multiline, max = 300)]
        pub summary: String,
        #[field(default = Format::Standard)]
        pub format: Format,
        pub rating: String,
        pub author: Option<Rel<Person>>,
        #[field(accept(image))]
        pub cover: Option<AssetId>,
        pub body: RichText,
        #[field(max = 10)]
        pub blocks: Blocks<PostBlock>,
    }

    pub fn configure(ox: &mut Oxleaf) {
        super::with_person::<Post>(ox);
    }
}

/// The variant "`title` with `max = 60`".
pub mod title_max_60 {
    use oxleaf::prelude::*;

    use super::{Format, Person, PostBlock};

    #[derive(ContentType)]
    #[content_type(children(Post))]
    pub struct Post {
        #[field(required, max = 60)]
        pub title: String,
        #[field(multiline, max = 300)]
        pub summary: String,
        #[field(default = Format::Standard)]
        pub format: Format,
        #[field(min = 1, max = 5)]
        pub rating: Option<i64>,
        pub author: Option<Rel<Person>>,
        #[field(accept(image))]
        pub cover: Option<AssetId>,
        pub body: RichText,
        #[field(max = 10)]
        pub blocks: Blocks<PostBlock>,
    }

    pub fn configure(ox: &mut Oxleaf) {
        super::with_person::<Post>(ox);
    }
}

/// The variant "`title` with `max = 200`".
pub mod title_max_200 {
    use oxleaf::prelude::*;

    use super::{Format, Person, PostBlock};

    #[derive(ContentType)]
    #[content_type(children(Post))]
    pub struct Post {
        #[field(required, max = 200)]
        pub title: String,
        #[field(multiline, max = 300)]
        pub summary: String,
        #[field(default = Format::Standard)]
        pub format: Format,
        #[field(min = 1, max = 5)]
        pub rating: Option<i64>,
        pub author: Option<Rel<Person>>,
        #[field(accept(image))]
        pub cover: Option<AssetId>,
        pub body: RichText,
        #[field(max = 10)]
        pub blocks: Blocks<PostBlock>,
    }

    pub fn configure(ox: &mut Oxleaf) {
        super::with_person::<Post>(ox);
    }
}

/// The variant "`Format` without `Video`".
pub mod format_without_video {
    use oxleaf::prelude::*;

    use super::{Person, PostBlock};

    #[derive(Options, Debug)]
    pub enum Format {
        Standard,
        Longread,
    }

    #[derive(ContentType)]
    #[content_type(children(Post))]
    pub struct Post {
        #[field(required, max = 120)]
        pub title: String,
        #[field(multiline, max = 300)]
        pub summary: String,
        #[field(default = Format::Standard)]
        pub format: Format,
        #[field(min = 1, max = 5)]
        pub rating: Option<i64>,
        pub author: Option<Rel<Person>>,
        #[field(accept(image))]
        pub cover: Option<AssetId>,
        pub body: RichText,
        #[field(max = 10)]
        pub blocks: Blocks<PostBlock>,
    }

    pub fn configure(ox: &mut Oxleaf) {
        super::with_person::<Post>(ox);
    }
}

/// The variant "`Format` with a fourth option `Audio`".
pub mod format_with_audio {
    use oxleaf::prelude::*;

    use super::{Person, PostBlock};

    #[derive(Options, Debug)]
    pub enum Format {
        Standard,
        Longread,
        Video,
        Audio,
    }

    #[derive(ContentType)]
    #[content_type(children(Post))]
    pub struct Post {
        #[field(required, max = 120)]
        pub title: String,
        #[field(multiline, max = 300)]
        pub summary: String,
        #[field(default = Format::Standard)]
        pub format: Format,
        #[field(min = 1, max = 5)]
        pub rating: Option<i64>,
        pub author: Option<Rel<Person>>,
        #[field(accept(image))]
        pub cover: Option<AssetId>,
        pub body: RichText,
        #[field(max = 10)]
        pub blocks: Blocks<PostBlock>,
    }

    pub fn configure(ox: &mut Oxleaf) {
        super::with_person::<Post>(ox);
    }
}

/// The variant "`summary` with `required`, and `blocks` with `min = 1`".
pub mod summary_required_blocks_min {
    use oxleaf::prelude::*;

    use super::{Format, Person, PostBlock};

    #[derive(ContentType)]
    #[content_type(children(Post))]
    pub struct Post {
        #[field(required, max = 120)]
        pub title: String,
        #[field(required, multiline, max = 300)]
        pub summary: String,
        #[field(default = Format::Standard)]
        pub format: Format,
        #[field(min = 1, max = 5)]
        pub rating: Option<i64>,
        pub author: Option<Rel<Person>>,
        #[field(accept(image))]
        pub cover: Option<AssetId>,
        pub body: RichText,
        #[field(min = 1, max = 10)]
        pub blocks: Blocks<PostBlock>,
    }

    pub fn configure(ox: &mut Oxleaf) {
        super::with_person::<Post>(ox);
    }
}

/// The variant "`rating` with `#[shared]`".
pub mod rating_shared {
    use oxleaf::prelude::*;

    use super::{Format, Person, PostBlock};

    #[derive(ContentType)]
    #[content_type(children(Post))]
    pub struct Post {
        #[field(required, max = 120)]
        pub title: String,
        #[field(multiline, max = 300)]
        pub summary: String,
        #[field(default = Format::Standard)]
        pub format: Format,
        #[field(min = 1, max = 5)]
        #[shared]
        pub rating: Option<i64>,
        pub author: Option<Rel<Person>>,
        #[field(accept(image))]
        pub cover: Option<AssetId>,
        pub body: RichText,
        #[field(max = 10)]
        pub blocks: Blocks<PostBlock>,
    }

    pub fn configure(ox: &mut Oxleaf) {
        super::with_person::<Post>(ox);
    }
}

/// The variant "`rating` with `#[field(min = 1, max = 5, follows = false)]`".
pub mod rating_not_following {
    use oxleaf::prelude::*;

    use super::{Format, Person, PostBlock};

    #[derive(ContentType)]
    #[content_type(children(Post))]
    pub struct Post {
        #[field(required, max = 120)]
        pub title: String,
        #[field(multiline, max = 300)]
        pub summary: String,
        #[field(default = Format::Standard)]
        pub format: Format,
        #[field(min = 1, max = 5, follows = false)]
        pub rating: Option<i64>,
        pub author: Option<Rel<Person>>,
        #[field(accept(image))]
        pub cover: Option<AssetId>,
        pub body: RichText,
        #[field(max = 10)]
        pub blocks: Blocks<PostBlock>,
    }

    pub fn configure(ox: &mut Oxleaf) {
        super::with_person::<Post>(ox);
    }
}

/// The variant "`rating` with `#[indexed]`".
pub mod rating_indexed {
    use oxleaf::prelude::*;

    use super::{Format, Person, PostBlock};

    #[derive(ContentType)]
    #[content_type(children(Post))]
    pub struct Post {
        #[field(required, max = 120)]
        pub title: String,
        #[field(multiline, max = 300)]
        pub summary: String,
        #[field(default = Format::Standard)]
        pub format: Format,
        #[field(min = 1, max = 5)]
        #[indexed]
        pub rating: Option<i64>,
        pub author: Option<Rel<Person>>,
        #[field(accept(image))]
        pub cover: Option<AssetId>,
        pub body: RichText,
        #[field(max = 10)]
        pub blocks: Blocks<PostBlock>,
    }

    pub fn configure(ox: &mut Oxleaf) {
        super::with_person::<Post>(ox);
    }
}

/// The variant "`PostBlock` without `Quote`".
pub mod post_block_without_quote {
    use oxleaf::prelude::*;

    use super::{Cta, Format, Person};

    #[derive(BlockSet)]
    pub enum PostBlock {
        Cta(Cta),
    }

    #[derive(ContentType)]
    #[content_type(children(Post))]
    pub struct Post {
        #[field(required, max = 120)]
        pub title: String,
        #[field(multiline, max = 300)]
        pub summary: String,
        #[field(default = Format::Standard)]
        pub format: Format,
        #[field(min = 1, max = 5)]
        pub rating: Option<i64>,
        pub author: Option<Rel<Person>>,
        #[field(accept(image))]
        pub cover: Option<AssetId>,
        pub body: RichText,
        #[field(max = 10)]
        pub blocks: Blocks<PostBlock>,
    }

    pub fn configure(ox: &mut Oxleaf) {
        super::with_person::<Post>(ox);
    }
}

/// The variant "`body` with `deny(bold)`".
pub mod body_deny_bold {
    use oxleaf::prelude::*;

    use super::{Format, Person, PostBlock};

    #[derive(ContentType)]
    #[content_type(children(Post))]
    pub struct Post {
        #[field(required, max = 120)]
        pub title: String,
        #[field(multiline, max = 300)]
        pub summary: String,
        #[field(default = Format::Standard)]
        pub format: Format,
        #[field(min = 1, max = 5)]
        pub rating: Option<i64>,
        pub author: Option<Rel<Person>>,
        #[field(accept(image))]
        pub cover: Option<AssetId>,
        #[field(deny(bold))]
        pub body: RichText,
        #[field(max = 10)]
        pub blocks: Blocks<PostBlock>,
    }

    pub fn configure(ox: &mut Oxleaf) {
        super::with_person::<Post>(ox);
    }
}

/// The variant "`body` with `allow(image)`".
pub mod body_allow_image {
    use oxleaf::prelude::*;

    use super::{Format, Person, PostBlock};

    #[derive(ContentType)]
    #[content_type(children(Post))]
    pub struct Post {
        #[field(required, max = 120)]
        pub title: String,
        #[field(multiline, max = 300)]
        pub summary: String,
        #[field(default = Format::Standard)]
        pub format: Format,
        #[field(min = 1, max = 5)]
        pub rating: Option<i64>,
        pub author: Option<Rel<Person>>,
        #[field(accept(image))]
        pub cover: Option<AssetId>,
        #[field(allow(image))]
        pub body: RichText,
        #[field(max = 10)]
        pub blocks: Blocks<PostBlock>,
    }

    pub fn configure(ox: &mut Oxleaf) {
        super::with_person::<Post>(ox);
    }
}

/// The variant "`Person` and the field `author` removed".
pub mod person_removed {
    use oxleaf::prelude::*;

    use super::{Format, PostBlock};

    #[derive(ContentType)]
    #[content_type(children(Post))]
    pub struct Post {
        #[field(required, max = 120)]
        pub title: String,
        #[field(multiline, max = 300)]
        pub summary: String,
        #[field(default = Format::Standard)]
        pub format: Format,
        #[field(min = 1, max = 5)]
        pub rating: Option<i64>,
        #[field(accept(image))]
        pub cover: Option<AssetId>,
        pub body: RichText,
        #[field(max = 10)]
        pub blocks: Blocks<PostBlock>,
    }

    pub fn configure(ox: &mut Oxleaf) {
        ox.content_type::<Post>();
        super::super::main_group(ox);
    }
}

/// The variant "a content type `Event` added".
pub mod event_added {
    use oxleaf::prelude::*;

    #[derive(ContentType)]
    pub struct Event {
        pub title: String,
    }

    pub fn configure(ox: &mut Oxleaf) {
        ox.content_type::<Event>();
        super::configure(ox);
    }
}

/// The variant "`Post` declared `non_routable` without children".
pub mod post_non_routable {
    use oxleaf::prelude::*;

    use super::{Format, Person, PostBlock};

    #[derive(ContentType)]
    #[content_type(non_routable)]
    pub struct Post {
        #[field(required, max = 120)]
        pub title: String,
        #[field(multiline, max = 300)]
        pub summary: String,
        #[field(default = Format::Standard)]
        pub format: Format,
        #[field(min = 1, max = 5)]
        pub rating: Option<i64>,
        pub author: Option<Rel<Person>>,
        #[field(accept(image))]
        pub cover: Option<AssetId>,
        pub body: RichText,
        #[field(max = 10)]
        pub blocks: Blocks<PostBlock>,
    }

    pub fn configure(ox: &mut Oxleaf) {
        super::with_person::<Post>(ox);
    }
}

/// The variant "`author` declared as `Vec<Rel<Person>>`".
pub mod author_multiple {
    use oxleaf::prelude::*;

    use super::{Format, Person, PostBlock};

    #[derive(ContentType)]
    #[content_type(children(Post))]
    pub struct Post {
        #[field(required, max = 120)]
        pub title: String,
        #[field(multiline, max = 300)]
        pub summary: String,
        #[field(default = Format::Standard)]
        pub format: Format,
        #[field(min = 1, max = 5)]
        pub rating: Option<i64>,
        pub author: Vec<Rel<Person>>,
        #[field(accept(image))]
        pub cover: Option<AssetId>,
        pub body: RichText,
        #[field(max = 10)]
        pub blocks: Blocks<PostBlock>,
    }

    pub fn configure(ox: &mut Oxleaf) {
        super::with_person::<Post>(ox);
    }
}

/// The variant "`rating` declared as `i64` with `default = 3`".
pub mod rating_required_number {
    use oxleaf::prelude::*;

    use super::{Format, Person, PostBlock};

    #[derive(ContentType)]
    #[content_type(children(Post))]
    pub struct Post {
        #[field(required, max = 120)]
        pub title: String,
        #[field(multiline, max = 300)]
        pub summary: String,
        #[field(default = Format::Standard)]
        pub format: Format,
        #[field(default = 3, min = 1, max = 5)]
        pub rating: i64,
        pub author: Option<Rel<Person>>,
        #[field(accept(image))]
        pub cover: Option<AssetId>,
        pub body: RichText,
        #[field(max = 10)]
        pub blocks: Blocks<PostBlock>,
    }

    pub fn configure(ox: &mut Oxleaf) {
        super::with_person::<Post>(ox);
    }
}

/// The variant "`title` with `#[label(en = "Headline")]`, and a panel
/// `Panel::tree("Posts").from("/")` added to the group `main`".
pub mod headline_and_panel {
    use oxleaf::prelude::*;

    use super::{Format, Person, PostBlock};

    #[derive(ContentType)]
    #[content_type(children(Post))]
    pub struct Post {
        #[field(required, max = 120)]
        #[label(en = "Headline")]
        pub title: String,
        #[field(multiline, max = 300)]
        pub summary: String,
        #[field(default = Format::Standard)]
        pub format: Format,
        #[field(min = 1, max = 5)]
        pub rating: Option<i64>,
        pub author: Option<Rel<Person>>,
        #[field(accept(image))]
        pub cover: Option<AssetId>,
        pub body: RichText,
        #[field(max = 10)]
        pub blocks: Blocks<PostBlock>,
    }

    pub fn configure(ox: &mut Oxleaf) {
        ox.content_type::<Post>();
        ox.content_type::<Person>();
        super::super::main_group_with(ox, |group| {
            group.panels("Content", [Panel::tree("Posts").from("/")]);
        });
    }
}

/// The variant "the site `main-nl` removed".
pub mod main_nl_removed {
    use oxleaf::prelude::*;

    pub fn configure(ox: &mut Oxleaf) {
        super::configure_types(ox);
        ox.site_group("main", |group| {
            group.site("main-en", |site| site.locale("en"));
        });
        super::super::admin_role(ox);
    }
}

/// The variant "a site `main-de` added to the group `main`".
pub mod main_de_added {
    use oxleaf::prelude::*;

    pub fn configure(ox: &mut Oxleaf) {
        super::configure_types(ox);
        super::super::main_group_with(ox, |group| {
            group.site("main-de", |site| site.locale("de").prefix("/de"));
        });
    }
}
