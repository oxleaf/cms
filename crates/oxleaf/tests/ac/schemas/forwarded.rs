//! The schema `Forwarded`: labels that reach the derives through a site's own declarative macros,
//! as `literal` and `expr` fragments, through one macro and through two. Registers `Card` in the
//! default site group `main` with the role `admin`.
//!
//! This module compiling is part of the check: before the derives read through the invisible
//! groups a forwarded fragment arrives in, every pair below failed to compile.

use oxleaf::prelude::*;

macro_rules! teaser {
    ($nl:literal, $plural:literal, $help:literal) => {
        #[derive(Block)]
        #[label(en = "Teaser", nl = $nl)]
        #[label_plural(en = $plural)]
        #[help(en = $help)]
        pub struct Teaser {
            #[label(nl = $nl)]
            pub heading: String,
        }
    };
}

macro_rules! card {
    ($tab:expr, $group:literal) => {
        #[derive(BlockSet)]
        #[picker(product(en = "Product", nl = $group))]
        pub enum CardBlock {
            #[picker(product)]
            Teaser(Teaser),
        }

        #[derive(ContentType)]
        #[tabs(main(nl = $tab))]
        pub struct Card {
            pub title: String,
            pub blocks: Blocks<CardBlock>,
        }
    };
}

/// Forwards its literals to `card!`: they pass through two macros, the tab as a `literal` and then
/// as an `expr`.
macro_rules! card_nl {
    ($tab:literal, $group:literal) => {
        card!($tab, $group);
    };
}

teaser!(
    "Uitgelicht",
    "Teaser blocks",
    "One product in the spotlight."
);
card_nl!("Inhoud", "Productblokken");

/// `Forwarded`: `Card` in the group `main`.
pub fn configure(ox: &mut Oxleaf) {
    ox.content_type::<Card>();
    super::main_group(ox);
}
