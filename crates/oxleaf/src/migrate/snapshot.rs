//! The schema snapshot: the file a site commits with the description, the registered migrations and
//! the site groups at the time it was written, so that a later diff shows what changed since.

use serde_json::{Map, Value};

use super::MigrationInfo;
use crate::schema::{SchemaDescription, SchemaError};
use crate::site::SiteRegistry;

/// The version of the snapshot file: its member `oxleaf_snapshot`.
const SNAPSHOT_VERSION: u64 = 1;

/// A site group and the handles of its sites, in declaration order.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct SiteGroupInfo {
    /// The site group's handle.
    pub handle: String,
    /// The handles of the group's sites, in declaration order.
    pub sites: Vec<String>,
}

impl SiteGroupInfo {
    /// The site groups of a site registry with their sites, both in declaration order: what a
    /// snapshot records and a diff compares.
    #[must_use]
    pub fn list(sites: &SiteRegistry) -> Vec<SiteGroupInfo> {
        sites
            .groups()
            .iter()
            .map(|group| SiteGroupInfo {
                handle: group.handle().to_owned(),
                sites: group
                    .sites()
                    .iter()
                    .map(|site| site.handle().to_owned())
                    .collect(),
            })
            .collect()
    }
}

/// The schema as a snapshot file records it: the description, the IDs of the registered content
/// migrations and the site groups.
#[derive(Clone, PartialEq, Debug)]
pub struct Snapshot {
    /// Ascending.
    pub migrations: Vec<String>,
    /// In declaration order.
    pub site_groups: Vec<SiteGroupInfo>,
    /// The schema description it records.
    pub schema: SchemaDescription,
}

impl Snapshot {
    /// The snapshot of the running code: its description, its site groups and the IDs of its
    /// registered migrations, ascending.
    #[must_use]
    pub fn current(
        schema: &SchemaDescription,
        site_groups: &[SiteGroupInfo],
        registered: &[MigrationInfo],
    ) -> Snapshot {
        let mut migrations: Vec<String> = registered.iter().map(|info| info.id.clone()).collect();
        migrations.sort();
        Snapshot {
            migrations,
            site_groups: site_groups.to_vec(),
            schema: schema.clone(),
        }
    }

    /// The file's content: the members `oxleaf_snapshot`, `migrations`, `site_groups` and
    /// `schema` in that order, `schema` in the description's canonical form, indented with two
    /// spaces, with `\n` line ends and one `\n` after the closing brace.
    #[must_use]
    pub fn to_json(&self) -> String {
        let mut root = Map::new();
        root.insert("oxleaf_snapshot".to_owned(), Value::from(SNAPSHOT_VERSION));
        root.insert(
            "migrations".to_owned(),
            Value::Array(
                self.migrations
                    .iter()
                    .map(|id| Value::from(id.as_str()))
                    .collect(),
            ),
        );
        root.insert(
            "site_groups".to_owned(),
            Value::Array(
                self.site_groups
                    .iter()
                    .map(|group| {
                        let mut object = Map::new();
                        object.insert("handle".to_owned(), Value::from(group.handle.as_str()));
                        object.insert(
                            "sites".to_owned(),
                            Value::Array(
                                group
                                    .sites
                                    .iter()
                                    .map(|site| Value::from(site.as_str()))
                                    .collect(),
                            ),
                        );
                        Value::Object(object)
                    })
                    .collect(),
            ),
        );
        root.insert("schema".to_owned(), self.schema.to_value());
        let mut json = serde_json::to_string_pretty(&Value::Object(root))
            .expect("a JSON value always serializes");
        json.push('\n');
        json
    }

    /// Reads a snapshot file's content, strictly: the four members with the right JSON types and
    /// no other member, `oxleaf_snapshot` equal to 1, and a `schema` that reads as a description.
    ///
    /// # Errors
    ///
    /// Returns [`SchemaError::InvalidJson`] for anything else.
    pub fn from_json(json: &str) -> Result<Snapshot, SchemaError> {
        let value: Value =
            serde_json::from_str(json).map_err(|error| invalid(&format!("not JSON: {error}")))?;
        let Value::Object(root) = value else {
            return Err(invalid("the snapshot is not a JSON object"));
        };
        const MEMBERS: [&str; 4] = ["oxleaf_snapshot", "migrations", "site_groups", "schema"];
        if let Some(unknown) = root.keys().find(|key| !MEMBERS.contains(&key.as_str())) {
            return Err(invalid(&format!("unknown member `{unknown}`")));
        }
        let member = |name: &str| {
            root.get(name)
                .ok_or_else(|| invalid(&format!("missing member `{name}`")))
        };
        if member("oxleaf_snapshot")?.as_u64() != Some(SNAPSHOT_VERSION) {
            return Err(invalid(&format!(
                "`oxleaf_snapshot` must be {SNAPSHOT_VERSION}"
            )));
        }
        let migrations = strings(member("migrations")?, "migrations")?;
        let Value::Array(groups) = member("site_groups")? else {
            return Err(invalid("`site_groups` must be an array"));
        };
        let site_groups = groups
            .iter()
            .map(site_group)
            .collect::<Result<Vec<SiteGroupInfo>, SchemaError>>()?;
        let schema = crate::schema::description_from_value(member("schema")?)?;
        Ok(Snapshot {
            migrations,
            site_groups,
            schema,
        })
    }
}

fn site_group(value: &Value) -> Result<SiteGroupInfo, SchemaError> {
    let Value::Object(object) = value else {
        return Err(invalid("a site group must be an object"));
    };
    if let Some(unknown) = object
        .keys()
        .find(|key| !matches!(key.as_str(), "handle" | "sites"))
    {
        return Err(invalid(&format!(
            "unknown member `{unknown}` in a site group"
        )));
    }
    let Some(Value::String(handle)) = object.get("handle") else {
        return Err(invalid("a site group's `handle` must be a string"));
    };
    let sites = strings(
        object
            .get("sites")
            .ok_or_else(|| invalid("missing member `sites` in a site group"))?,
        "sites",
    )?;
    Ok(SiteGroupInfo {
        handle: handle.clone(),
        sites,
    })
}

fn strings(value: &Value, name: &str) -> Result<Vec<String>, SchemaError> {
    let invalid_array = || invalid(&format!("`{name}` must be an array of strings"));
    let Value::Array(items) = value else {
        return Err(invalid_array());
    };
    items
        .iter()
        .map(|item| item.as_str().map(str::to_owned).ok_or_else(invalid_array))
        .collect()
}

fn invalid(problem: &str) -> SchemaError {
    SchemaError::InvalidJson(format!("schema snapshot: {problem}"))
}
