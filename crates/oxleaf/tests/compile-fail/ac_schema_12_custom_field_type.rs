// expect: custom field types are not supported
//
// AC-SCHEMA-12 (CE-05): `FieldValue` is sealed; a site cannot add a field type.

pub struct Money;

impl oxleaf::schema::FieldValue for Money {}

fn main() {}
