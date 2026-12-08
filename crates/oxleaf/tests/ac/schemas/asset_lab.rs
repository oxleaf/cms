//! The schema `AssetLab`: a small app for the asset ACs that need settings or roles the UX fixture
//! does not have. Built with [`builder`] (the registration of [`configure`] and the four users), no
//! content.
//!
//! - Site group `lab` ("Lab") with one site `lab-en` ("English", locale `en`, no prefix).
//! - Content type `doc` (routable, children `doc`): `title` (text, the title source), `image` (an
//!   asset, images only), `body` (rich text whose profile allows images).
//! - Panel: the tree panel "Docs" from `/`.
//! - Asset settings: the default file types plus `FileType::AVIF` and the custom type `docx` with
//!   the signature `50 4B 03 04` at offset 0; the default limits.
//! - Roles: `manager` (leaf actions `view`, `edit`, `publish`, `delete`, `move`; `assets.view`,
//!   `assets.upload`, `assets.edit`, `assets.delete`), `writer` (`view`, `edit`; `assets.view`),
//!   `librarian` (`view`; the four asset capabilities), `outsider` (`view`; no capability), and
//!   `lab-admin`, registered after the four and assigned to nobody, with the single capability
//!   `users.manage`: an app in which no role holds `users.manage` does not boot (boot check 4).
//! - Users: `uma` (`manager` on `lab`), `wim` (`writer` on `lab`), `lib` (`librarian` on the site
//!   `lab-en`), `vic` (`outsider` on `lab`).
//!
//! - Transforms, in this order: `cover` (300 × 200), `w300` (width 300), `h200` (height 200), `box`
//!   (300 × 300, contain), `big` (width 2000), `banner` (1200 × 600), `strip` (100 × 300, density
//!   1), `png-only`, `jpeg-flat` and `webp-only` (width 200, density 1, PNG, JPEG and WebP).

use oxleaf::prelude::*;
use oxleaf::testing::{SeedUser, TestApp, TestAppBuilder};

/// "Given the schema `AssetLab`": its registration and its users.
pub fn builder() -> TestAppBuilder {
    with(configure)
}

/// "The schema `AssetLab` changed so that …": the registration `configure` with the users of the
/// schema.
pub fn with(configure: fn(&mut Oxleaf)) -> TestAppBuilder {
    let mut builder = TestApp::builder().configure(configure);
    for user in users() {
        builder = builder.user(user);
    }
    builder
}

/// The four users of `AssetLab`.
pub fn users() -> Vec<SeedUser> {
    let user = |name, email, role, scope| SeedUser {
        name,
        email,
        admin_language: "en",
        assignments: vec![(role, scope, None)],
    };
    vec![
        user("Uma", "uma@asset-lab.test", "manager", "lab"),
        user("Wim", "wim@asset-lab.test", "writer", "lab"),
        user("Lib", "lib@asset-lab.test", "librarian", "lab-en"),
        user("Vic", "vic@asset-lab.test", "outsider", "lab"),
    ]
}

/// `doc` of `AssetLab`.
#[derive(ContentType)]
#[content_type(children(Doc))]
pub struct Doc {
    #[field(title)]
    pub title: String,
    #[field(accept(image))]
    pub image: Option<AssetId>,
    #[field(allow(image))]
    pub body: RichText,
}

/// The registration of `AssetLab`.
pub fn configure(ox: &mut Oxleaf) {
    sites_types_and_roles(ox);
    ox.assets(|assets| {
        assets.allow(allowed());
    });
    transforms(ox);
}

/// The ten transforms of `AssetLab`, in their order.
pub fn transforms(ox: &mut Oxleaf) {
    for transform in transform_list() {
        ox.transform(transform);
    }
}

/// The transforms of `AssetLab` as values, in their order.
pub fn transform_list() -> Vec<Transform> {
    vec![
        Transform::new("cover").width(300).height(200),
        Transform::new("w300").width(300),
        Transform::new("h200").height(200),
        Transform::new("box")
            .width(300)
            .height(300)
            .fit(Fit::Contain),
        Transform::new("big").width(2000),
        Transform::new("banner").width(1200).height(600),
        Transform::new("strip")
            .width(100)
            .height(300)
            .densities([1]),
        Transform::new("png-only")
            .width(200)
            .format(OutputFormat::Png)
            .densities([1]),
        Transform::new("jpeg-flat")
            .width(200)
            .format(OutputFormat::Jpeg)
            .densities([1]),
        Transform::new("webp-only")
            .width(200)
            .format(OutputFormat::Webp)
            .densities([1]),
    ]
}

/// The registration of `AssetLab` without its asset settings, for a variant that sets its own.
pub fn sites_types_and_roles(ox: &mut Oxleaf) {
    ox.content_type::<Doc>();
    ox.site_group("lab", |group| {
        group.name("Lab");
        group.site("lab-en", |site| site.name("English").locale("en"));
        group.panels("Content", [Panel::tree("Docs").from("/")]);
    });
    let assets = [
        Capability::AssetsView,
        Capability::AssetsUpload,
        Capability::AssetsEdit,
        Capability::AssetsDelete,
    ];
    ox.role(
        Role::new("manager")
            .allow([View, Edit, Publish, Delete, Move])
            .capabilities(assets),
    );
    ox.role(
        Role::new("writer")
            .allow([View, Edit])
            .capabilities([Capability::AssetsView]),
    );
    ox.role(Role::new("librarian").allow([View]).capabilities(assets));
    ox.role(Role::new("outsider").allow([View]));
    ox.role(Role::new("lab-admin").capabilities([Capability::UsersManage]));
}

/// The allowed file types of `AssetLab`: the defaults, AVIF and `docx`.
pub fn allowed() -> Vec<FileType> {
    let mut types = FileType::defaults();
    types.push(FileType::AVIF);
    types.push(
        FileType::custom(
            "docx",
            &["docx"],
            "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
            AssetKind::Document,
        )
        .signature(0, &[0x50, 0x4B, 0x03, 0x04]),
    );
    types
}
