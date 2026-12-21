//! Reading content: the public Rust query API.
//!
//! The site side of an app reads with it, routing finds a leaf by its path with it, and a Rust
//! frontend uses it instead of an adapter. It needs no renderer feature of the crate.
//!
//! ```ignore
//! use oxleaf::Leaf;
//!
//! let news = Leaf::<Article>::query()
//!     .site("demo-en")
//!     .where_rel("category", category)
//!     .order_by("-published_at")
//!     .limit(20)
//!     .get(&storage)
//!     .await?;
//! ```
//!
//! [`Leaf::query`] starts a query over one content type and [`leaves`] one over any;
//! [`Leaf::find`], [`Leaf::by_path`], [`by_path`] and [`ancestors`] read single leaves and the
//! line above one. Reads are published unless a query asks for the working draft. A read runs on
//! a [`Source`]: the storage handle, or the transaction of an action to read its own writes. A
//! site is named by anything that implements [`SiteKey`]. Paged reads return a [`Page`], which
//! converts into the framework's `Paginator` for site rendering.
//!
//! Every query becomes its data form, a [`QuerySpec`], which `StorageRead::find` and
//! `StorageRead::count` run: this module adds no SQL of its own, and a query is checked completely
//! before any statement runs. A refused query is a [`QueryError`], which a caller gets as
//! `StorageError::Query`.

mod builder;
mod error;
mod leaf;
mod page;
mod scope;
mod source;
mod spec;

pub use self::builder::{ChildFilters, LeafQuery};
pub use self::error::QueryError;
pub use self::leaf::{Leaf, ancestors, by_path, leaves};
pub use self::page::Page;
pub use self::scope::{ReadScope, ScopeRule, TreeSet};
pub use self::source::{SiteKey, Source};
pub use self::spec::{Filter, Found, Load, OrderBy, OrderKey, QuerySpec, SystemKey};
