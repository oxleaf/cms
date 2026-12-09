//! The content model: content types, blocks and field groups, declared in code and registered in
//! `src/oxleaf.rs`. A change here is a schema change: check it with `oxleaf:schema:diff`.

mod article;
mod blocks;
mod category;
mod menu;
mod page;
mod settings;

pub use article::Article;
pub use blocks::{
    Column, ColumnContent, ColumnSet, Columns, Cta, Gallery, Hero, Image, PageBlock, Quote, Text,
};
pub use category::Category;
pub use menu::{Menu, MenuItem};
pub use page::Page;
pub use settings::{Network, Settings, SocialLink};
