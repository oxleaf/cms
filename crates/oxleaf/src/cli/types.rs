//! `oxleaf:types`: writes the TypeScript declarations of the schema description, the sites and
//! the transforms, or checks that the written file is current. It reads only the description, the
//! site registry and the transform handles, never the database.

use std::path::Path;

use laravel::console::{Command, Console, clap};

use crate::schema::SchemaDescription;
use crate::site::SiteRegistry;
use crate::typegen::{TransformHandles, TypegenInput, generate};

/// Where the file goes, relative to the working directory.
pub(super) const DEFAULT_OUT: &str = "resources/js/types/oxleaf.d.ts";

/// The exit code of `--check` when the file is missing or differs.
const OUT_OF_DATE: u8 = 10;

/// Generate TypeScript from the schema description.
#[derive(clap::Parser, Debug)]
#[command(name = "oxleaf:types")]
pub(crate) struct TypesCommand {
    /// The declaration file.
    #[arg(long, default_value = DEFAULT_OUT)]
    out: String,
    /// Write nothing; exit 10 when the file is missing or differs from what would be generated.
    #[arg(long)]
    check: bool,
}

impl Command for TypesCommand {
    async fn handle(self, console: &mut Console) -> laravel::Result<u8> {
        let schema = laravel::resolve::<SchemaDescription>().await?;
        let registry = laravel::resolve::<SiteRegistry>().await?;
        let transforms = laravel::resolve::<TransformHandles>().await?;
        let sites: Vec<String> = registry
            .sites()
            .map(|site| site.handle().to_owned())
            .collect();
        let file = generate(&TypegenInput {
            schema: &schema,
            sites: &sites,
            transforms: transforms.handles(),
        });

        if self.check {
            return Ok(match std::fs::read(&self.out) {
                Ok(written) if written == file.as_bytes() => {
                    console.line("Up to date.");
                    0
                }
                _ => {
                    console.line(format!("Out of date: {}", self.out));
                    OUT_OF_DATE
                }
            });
        }
        super::schema::write(Path::new(&self.out), &file).map_err(|error| {
            laravel::Error::msg(format!("oxleaf: cannot write {}: {error}", self.out))
        })?;
        console.line(format!("Wrote {}.", self.out));
        Ok(0)
    }
}
