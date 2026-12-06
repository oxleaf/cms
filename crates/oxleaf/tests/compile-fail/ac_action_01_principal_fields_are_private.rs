// expect: private
//
// AC-ACTION-01: the fields of `Principal` are private, so only its constructors build one and only
// the valid combinations exist.

fn main() {
    let p = oxleaf::action::Principal {
        actor: oxleaf::action::Actor::System,
        source: oxleaf::action::Source::Admin,
    };
    let _ = p;
}
