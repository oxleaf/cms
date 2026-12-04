// expect: `to(...)` is only allowed on `Rel` without a type parameter
//
// AC-SCHEMA-62 (CE-21): `Rel<Person>` already names its one target type.

use oxleaf::prelude::*;

#[derive(ContentType)]
#[content_type(non_routable)]
pub struct Person {
    pub title: String,
}

#[derive(ContentType)]
pub struct Page {
    pub title: String,
    #[field(to(Person))]
    pub owner: Option<Rel<Person>>,
}

fn main() {}
