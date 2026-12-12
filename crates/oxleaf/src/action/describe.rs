//! The read `schema_describe`: the content model, and the site groups, sites and panels the
//! principal may see, with what it may do there. For an agent it is the first call.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{Error, Read, ReadCx, ReadMeta};
use crate::asset::AssetsConfigJson;
use crate::auth::{Capability, LeafAction, SiteAccess};

/// The input of `schema_describe`: no fields (`{}`).
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema,
)]
#[serde(deny_unknown_fields)]
pub struct SchemaDescribe {}

/// What `schema_describe` returns.
#[derive(Clone, Debug, PartialEq, Serialize, schemars::JsonSchema)]
pub struct SchemaView {
    /// The canonical JSON form of the schema description, unfiltered: the content model is code,
    /// not content. That includes its `panels` member.
    pub schema: Value,
    /// The site groups with a site the principal holds something on, in the order of `oxleaf.rs`.
    pub site_groups: Vec<SiteGroupView>,
    /// The install-wide capabilities the principal holds, in their declaration order.
    pub capabilities: Vec<Capability>,
    /// The upload limits, the allowed file types and the transforms.
    pub assets: AssetsConfigJson,
}

/// One site group of [`SchemaView`]: the site group's members and the panels the principal holds on
/// at least one of its sites.
#[derive(Clone, Debug, PartialEq, Serialize, schemars::JsonSchema)]
pub struct SiteGroupView {
    /// The site group's handle, as declared in `oxleaf.rs`.
    pub handle: String,
    /// The site group's display name.
    pub name: String,
    /// The sites of the group the principal holds something on, in group order.
    pub sites: Vec<SiteView>,
    /// The `PanelJson` of every panel of the group the principal holds on at least one site, in
    /// declared order.
    pub panels: Vec<Value>,
}

/// One site of a [`SiteGroupView`]: the site's members, then `can` and `capabilities`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, schemars::JsonSchema)]
pub struct SiteView {
    /// The site's handle, as declared in `oxleaf.rs`: `"demo-en"`.
    pub handle: String,
    /// The site's display name.
    pub name: String,
    /// The canonical locale.
    pub locale: String,
    /// `"https://example.com"`.
    pub origin: String,
    /// `""` or `"/nl"`.
    pub prefix: String,
    /// `Site::url("/")`: the origin followed by the path prefix and `/`.
    pub url: String,
    /// The handle of the site this site follows; left out for a site that follows none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub follows: Option<String>,
    /// The leaf actions the principal holds on this site, with any panel.
    pub can: Vec<LeafAction>,
    /// The scoped capabilities the principal holds on this site.
    pub capabilities: Vec<Capability>,
}

/// `schema_describe`: any principal.
impl Read for SchemaDescribe {
    type Output = SchemaView;
    const META: ReadMeta = ReadMeta {
        name: "schema_describe",
        struct_name: "SchemaDescribe",
        title: "Describe the schema",
        description: "Returns the content model with every content type and its fields, and the \
                      site groups, sites and panels you may work on, with the leaf actions and \
                      capabilities you hold on each site. Call it first.",
        needs: &[],
        user_only: false,
        cli: true,
        mcp: true,
    };

    async fn run(self, cx: &ReadCx<'_>) -> Result<SchemaView, Error> {
        let summary = cx.access().summary(cx.principal()).await;
        let schema = cx.schema();
        let site_groups = cx
            .sites()
            .groups()
            .iter()
            .filter_map(|group| {
                let held: Vec<&SiteAccess> = summary
                    .sites
                    .iter()
                    .filter(|access| access.site_group == group.handle())
                    .collect();
                let sites: Vec<SiteView> = group
                    .sites()
                    .iter()
                    .filter_map(|site| {
                        let access = held.iter().find(|access| access.site == site.handle())?;
                        Some(SiteView {
                            handle: site.handle().to_owned(),
                            name: site.name().to_owned(),
                            locale: site.locale().to_owned(),
                            origin: site.origin().to_owned(),
                            prefix: site.prefix().to_owned(),
                            url: site.url("/"),
                            follows: site.follows().map(str::to_owned),
                            can: access.leaf_actions.clone(),
                            capabilities: access.capabilities.clone(),
                        })
                    })
                    .collect();
                if sites.is_empty() {
                    return None;
                }
                let panels = schema
                    .panels(group.handle())
                    .iter()
                    .filter(|panel| {
                        held.iter().any(|access| {
                            access.panels.iter().any(|held| held.panel == panel.handle)
                        })
                    })
                    .map(crate::schema::PanelDef::to_value)
                    .collect();
                Some(SiteGroupView {
                    handle: group.handle().to_owned(),
                    name: group.name().to_owned(),
                    sites,
                    panels,
                })
            })
            .collect();
        Ok(SchemaView {
            schema: schema.to_value(),
            site_groups,
            capabilities: summary.capabilities,
            assets: cx.asset_settings().json(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_input_is_the_empty_object() {
        assert_eq!(
            serde_json::from_value::<SchemaDescribe>(serde_json::json!({})).ok(),
            Some(SchemaDescribe {})
        );
        assert!(serde_json::from_value::<SchemaDescribe>(serde_json::json!({ "x": 1 })).is_err());
    }
}
