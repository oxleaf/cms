//! The registered migrations: what `Oxleaf::migration` stores, the ID check of the boot, and the
//! list the app's container holds.

use std::any::TypeId;

use super::{ContentMigration, MigrationPlan};
use crate::schema::{MigrationIdError, SchemaError};

/// A registered migration, as described by the registration's information.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MigrationInfo {
    /// The migration's `ID`.
    pub id: String,
    /// The change keys it covers, as its `COVERS` lists them.
    pub covers: Vec<String>,
}

/// What `Oxleaf::migration::<M>()` stores: plain values and a function that builds the plan.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Registered {
    type_id: TypeId,
    pub(crate) id: &'static str,
    pub(crate) covers: &'static [&'static str],
    up: fn(&mut MigrationPlan),
}

impl Registered {
    pub(crate) fn of<M: ContentMigration>() -> Registered {
        Registered {
            type_id: TypeId::of::<M>(),
            id: M::ID,
            covers: M::COVERS,
            up: up::<M>,
        }
    }

    /// Whether this is the registration of the same Rust type.
    pub(crate) fn same_type(&self, other: &Registered) -> bool {
        self.type_id == other.type_id
    }

    pub(crate) fn info(&self) -> MigrationInfo {
        MigrationInfo {
            id: self.id.to_owned(),
            covers: self.covers.iter().map(|key| (*key).to_owned()).collect(),
        }
    }

    /// The migration's plan: a new value of the type declares its steps.
    pub(crate) fn plan(&self) -> MigrationPlan {
        let mut plan = MigrationPlan::new();
        (self.up)(&mut plan);
        plan
    }
}

fn up<M: ContentMigration>(plan: &mut MigrationPlan) {
    M::default().up(plan);
}

/// The registered migrations in ascending order of their IDs (byte order): an instance of the app's
/// container that needs no storage, so the commands that only describe the schema read it without
/// a database connection.
#[derive(Debug)]
pub(crate) struct RegisteredMigrations(Vec<Registered>);

impl RegisteredMigrations {
    pub(crate) fn new(registered: &[Registered]) -> RegisteredMigrations {
        let mut sorted = registered.to_vec();
        sorted.sort_by(|a, b| a.id.cmp(b.id));
        RegisteredMigrations(sorted)
    }

    /// The registrations, ascending by ID.
    pub(crate) fn entries(&self) -> &[Registered] {
        &self.0
    }

    /// What `Migrations::registered` returns: one entry per registration, ascending by ID.
    pub(crate) fn infos(&self) -> Vec<MigrationInfo> {
        self.0.iter().map(Registered::info).collect()
    }
}

/// Adds the errors of the migration IDs to the boot's check of the content model: once per ID that
/// does not match `YYYY_MM_DD_HHMMSS_name`, and once per ID that two registrations share, in the
/// order the IDs were first registered.
pub(crate) fn check_ids(registered: &[Registered], errors: &mut Vec<SchemaError>) {
    let mut seen: Vec<&str> = Vec::new();
    for registration in registered {
        let id = registration.id;
        if seen.contains(&id) {
            continue;
        }
        seen.push(id);
        if !valid_id(id) {
            errors.push(SchemaError::Migration {
                id: id.to_owned(),
                reason: MigrationIdError::Invalid,
            });
        }
        if registered.iter().filter(|other| other.id == id).count() > 1 {
            errors.push(SchemaError::Migration {
                id: id.to_owned(),
                reason: MigrationIdError::Duplicate,
            });
        }
    }
}

/// Whether `id` matches `^[0-9]{4}_[0-9]{2}_[0-9]{2}_[0-9]{6}_[a-z0-9]+(_[a-z0-9]+)*$`.
pub(crate) fn valid_id(id: &str) -> bool {
    let mut parts = id.splitn(5, '_');
    let digits = |part: Option<&str>, length: usize| {
        part.is_some_and(|part| part.len() == length && part.bytes().all(|b| b.is_ascii_digit()))
    };
    digits(parts.next(), 4)
        && digits(parts.next(), 2)
        && digits(parts.next(), 2)
        && digits(parts.next(), 6)
        && parts.next().is_some_and(|name| {
            name.split('_').all(|word| {
                !word.is_empty()
                    && word
                        .bytes()
                        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
            })
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct First;
    impl ContentMigration for First {
        const ID: &'static str = "2026_01_02_000000_first";
        const COVERS: &'static [&'static str] = &["content-type.post.field.summary.removed"];
        fn up(&self, plan: &mut MigrationPlan) {
            plan.rename_block("quote", "cite");
        }
    }

    #[derive(Default)]
    struct Second;
    impl ContentMigration for Second {
        const ID: &'static str = "2026_01_01_000000_second";
        fn up(&self, _: &mut MigrationPlan) {}
    }

    #[derive(Default)]
    struct SecondAgain;
    impl ContentMigration for SecondAgain {
        const ID: &'static str = "2026_01_01_000000_second";
        fn up(&self, _: &mut MigrationPlan) {}
    }

    #[derive(Default)]
    struct Dashed;
    impl ContentMigration for Dashed {
        const ID: &'static str = "rename-summary";
        fn up(&self, _: &mut MigrationPlan) {}
    }

    #[test]
    fn valid_ids_have_a_time_stamp_and_a_snake_case_name() {
        for id in [
            "2026_01_01_000000_move_summary",
            "0000_00_00_000000_a",
            "2026_12_31_235959_v2_of_9_steps",
        ] {
            assert!(valid_id(id), "{id}");
        }
        for id in [
            "rename-summary",
            "",
            "2026_01_01_000000",
            "2026_01_01_000000_",
            "2026_01_01_000000__name",
            "2026_01_01_000000_name_",
            "2026_01_01_000000_Name",
            "2026_01_01_000000_na-me",
            "2026_1_01_000000_name",
            "2026_01_01_00000_name",
            "20260_01_01_000000_name",
            "2026-01-01_000000_name",
            "2026_01_01_000000_naïve",
            "２０２６_01_01_000000_name",
        ] {
            assert!(!valid_id(id), "{id}");
        }
    }

    #[test]
    fn an_invalid_id_and_a_shared_id_give_one_error_each() {
        let registered = [
            Registered::of::<Dashed>(),
            Registered::of::<Second>(),
            Registered::of::<First>(),
            Registered::of::<SecondAgain>(),
            Registered::of::<Dashed>(),
        ];
        let mut errors = Vec::new();

        check_ids(&registered, &mut errors);

        assert_eq!(
            errors,
            [
                SchemaError::Migration {
                    id: "rename-summary".to_owned(),
                    reason: MigrationIdError::Invalid,
                },
                SchemaError::Migration {
                    id: "rename-summary".to_owned(),
                    reason: MigrationIdError::Duplicate,
                },
                SchemaError::Migration {
                    id: "2026_01_01_000000_second".to_owned(),
                    reason: MigrationIdError::Duplicate,
                },
            ]
        );
    }

    #[test]
    fn valid_unique_ids_give_no_error() {
        let mut errors = Vec::new();

        check_ids(
            &[Registered::of::<First>(), Registered::of::<Second>()],
            &mut errors,
        );

        assert_eq!(errors, []);
    }

    #[test]
    fn the_list_is_ascending_by_id_with_the_covered_keys() {
        let list =
            RegisteredMigrations::new(&[Registered::of::<First>(), Registered::of::<Second>()]);

        assert_eq!(
            list.infos(),
            [
                MigrationInfo {
                    id: "2026_01_01_000000_second".to_owned(),
                    covers: Vec::new(),
                },
                MigrationInfo {
                    id: "2026_01_02_000000_first".to_owned(),
                    covers: vec!["content-type.post.field.summary.removed".to_owned()],
                },
            ]
        );
        assert_eq!(list.entries()[1].id, "2026_01_02_000000_first");
    }

    #[test]
    fn the_plan_of_a_registration_is_what_its_up_declares() {
        let plan = Registered::of::<First>().plan();

        assert!(format!("{plan:?}").contains("(\"quote\", \"cite\")"));
        assert!(Registered::of::<First>().same_type(&Registered::of::<First>()));
        assert!(!Registered::of::<Second>().same_type(&Registered::of::<SecondAgain>()));
    }
}
