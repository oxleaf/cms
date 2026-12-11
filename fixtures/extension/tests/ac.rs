//! The tests of the fixture extension: kit apps over the UX fixture with `Shop`, one module per AC
//! prefix in `tests/ac/<prefix in lower case>.rs`, and the test extensions in `tests/support/`.

#[path = "ac/aext.rs"]
mod aext;
#[path = "ac/ares.rs"]
mod ares;
#[path = "ac/aslot.rs"]
mod aslot;
#[path = "support/mod.rs"]
mod support;
