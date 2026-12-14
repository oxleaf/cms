//! The registration of this site: its content model, sites, panels, roles, image transforms and
//! how its pages render. `src/app.rs` hands [`configure`] to Oxleaf's service provider.

use oxleaf::Leaf;
use oxleaf::action::ErrorData;
use oxleaf::delivery::{BoxFuture, LeafProps, PropsContext, PropsExtension};
use oxleaf::prelude::*;
use oxleaf::storage::Storage;
use oxleaf::{Error, ErrorKind};
use serde_json::{Map, Value};

use crate::content::{Article, Category, Menu, Page, Settings};

/// The first site owns the root URL and the paths the panels use.
pub(crate) const SITES: &[&str] = &["en", "nl"];

/// What this site registers. Everything here is fixed at boot.
pub fn configure(ox: &mut Oxleaf) {
    ox.content_type::<Page>();
    ox.content_type::<Article>();
    ox.content_type::<Category>();
    ox.content_type::<Menu>();
    ox.content_type::<Settings>();

    ox.strings("en", include_str!("../resources/strings/en.json"))
        .locale("nl", include_str!("../resources/strings/nl.json"));

    ox.site_group("main", |group| {
        group.name("Website");
        if SITES.contains(&"en") {
            group.site("en", |site| site.name("English").locale("en"));
        }
        if SITES.contains(&"nl") {
            group.site("nl", |site| {
                let dutch = site.name("Nederlands").locale("nl");
                if SITES[0] == "nl" {
                    dutch
                } else {
                    dutch.prefix("/nl")
                }
            });
        }
        let (news, categories) = if SITES[0] == "nl" {
            ("/nieuws", "/categorieen")
        } else {
            ("/news", "/categories")
        };

        group.panels(
            "Content",
            [
                Panel::tree(Label::new("Pages").with("nl", "Pagina's"))
                    .from("/")
                    .exclude([news, categories]),
                Panel::list(Label::new("News").with("nl", "Nieuws"))
                    .from(news)
                    .content_type::<Article>()
                    .sort_by("-published_at")
                    .columns(["title", "status", "published_at", "category"]),
            ],
        );
        group.panels(
            "Data",
            [
                Panel::list(Label::new("Categories").with("nl", "Categorieën"))
                    .from(categories)
                    .content_type::<Category>()
                    .sort_by("title"),
                Panel::single(Label::new("Main menu").with("nl", "Hoofdmenu"))
                    .leaf("/_data/main-menu"),
                Panel::single(Label::new("Settings").with("nl", "Instellingen"))
                    .leaf("/_data/settings"),
            ],
        );
    });

    for role in Role::defaults() {
        ox.role(role);
    }

    ox.transform(Transform::new("card").width(600).height(400));
    ox.transform(Transform::new("square").width(400).height(400));
    ox.transform(Transform::new("wide").width(1200).height(500));

    ox.renderer(oxleaf::render::inertia::renderer())
        .layout_leaf("main_menu", "/_data/main-menu")
        .layout_leaf("settings", "/_data/settings")
        .not_found_page("NotFound")
        .extend("category", ArticleList::InCategory)
        .extend("page", ArticleList::Children);
}

/// The articles a page lists under `data.articles`: the published ones of the current site,
/// newest first, as leaf references.
enum ArticleList {
    /// The articles whose category is the rendered category: at most 20.
    InCategory,
    /// The articles that are children of the rendered page: at most 10.
    Children,
}

impl PropsExtension for ArticleList {
    fn extend<'a>(
        &'a self,
        cx: &'a PropsContext<'a>,
        props: &'a LeafProps,
    ) -> BoxFuture<'a, Result<Map<String, Value>, Error>> {
        Box::pin(async move {
            let storage = laravel::resolve::<dyn Storage>().await.map_err(|error| {
                Error::new(ErrorKind::Internal, error.to_string(), ErrorData::None)
            })?;
            let query = Leaf::<Article>::query()
                .site(cx.site())
                .order_by("-published_at");
            let query = match self {
                ArticleList::InCategory => query.where_rel("category", props.leaf.id).limit(20),
                ArticleList::Children => query.children_of(props.leaf.id).limit(10),
            };
            let ids: Vec<LeafId> = query
                .summaries(&*storage)
                .await?
                .into_iter()
                .map(|article| article.id)
                .collect();
            let articles = cx.leaf_refs(&ids).await?;
            let mut data = Map::new();
            data.insert(
                "articles".to_owned(),
                serde_json::to_value(articles).map_err(|error| {
                    Error::new(ErrorKind::Internal, error.to_string(), ErrorData::None)
                })?,
            );
            Ok(data)
        })
    }
}
