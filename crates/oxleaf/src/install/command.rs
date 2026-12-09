//! `oxleaf:install`: adds Oxleaf to an existing Laravel Rust app by writing source files.
//!
//! It checks its preconditions first and writes nothing when one fails (exit code 10). Then it
//! runs its steps in order: the scaffold `src/oxleaf.rs`, the provider line in `src/app.rs`, the
//! module declaration, the site variable in `.env.example` and `.env`, the asset directory in
//! `.gitignore`, a first page and block, and the migrations, which need nothing. A rule that
//! does not match leaves its place alone and reports the step as `manual` with the text to add
//! (exit code 11). A second run changes no byte.

use std::path::PathBuf;

use laravel::console::{Console, clap};

use super::plan::{self, Options, Renderer};

/// The exit code of a failed precondition.
const PRECONDITION_FAILED: u8 = 10;

/// The exit code of a run with a step to finish by hand.
const MANUAL_STEP: u8 = 11;

/// Add Oxleaf to an existing Laravel Rust app.
#[derive(clap::Parser, Debug)]
#[command(name = "oxleaf:install")]
pub(crate) struct InstallCommand {
    /// The app's root directory; the current directory by default.
    #[arg(long)]
    root: Option<PathBuf>,
    /// The adapter the scaffold registers; by default the one adapter feature that the `oxleaf`
    /// dependency enables.
    #[arg(long, value_parser = crate::render::scaffold::FEATURES)]
    renderer: Option<String>,
    /// The handle of the one site the scaffold defines.
    #[arg(long, default_value = "main")]
    site: String,
    /// That site's locale.
    #[arg(long, default_value = "en")]
    locale: String,
    /// Print the plan and write nothing.
    #[arg(long)]
    dry_run: bool,
    /// Print the result as one JSON object instead of lines.
    #[arg(long)]
    json: bool,
}

impl laravel::console::Command for InstallCommand {
    async fn handle(self, console: &mut Console) -> laravel::Result<u8> {
        let options = Options {
            root: self.root.unwrap_or_else(|| PathBuf::from(".")),
            renderer: self.renderer.as_deref().and_then(Renderer::of),
            site: self.site,
            locale: self.locale,
        };
        let plan = match plan::plan(&options) {
            Ok(plan) => plan,
            Err(problems) => {
                for problem in problems {
                    console.error(problem);
                }
                return Ok(PRECONDITION_FAILED);
            }
        };
        if !self.dry_run {
            plan.apply()
                .map_err(|problem| laravel::Error::msg(format!("oxleaf: {problem}")))?;
        }
        if self.json {
            console.line(plan.json().to_string());
        } else {
            for line in plan.lines() {
                console.line(line);
            }
        }
        Ok(if plan.has_manual() { MANUAL_STEP } else { 0 })
    }
}
