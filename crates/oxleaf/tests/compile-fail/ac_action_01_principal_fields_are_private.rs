// expect: private
//
// AC-ACTION-01: the fields of `Principal` are private, so only its constructors build one and only
// the combinations of docs/spec/actions.md 2.1 exist.

fn main() {
    let p = oxleaf::action::Principal {
        actor: oxleaf::action::Actor::System,
        source: oxleaf::action::Source::Admin,
    };
    let _ = p;
}
