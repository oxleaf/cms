//! The local-file options of `oxleaf:asset:create`: `--file <path> [--folder <folder path>]
//! [--filename <name>]`, in place of `--upload <upload id>`.
//!
//! With `--file` the command stages the file's bytes as an upload of the actor
//! (`oxleaf::asset::stage_upload`), with the file's own name unless `--filename` names another,
//! and then dispatches `CreateAsset` with the returned upload, as every other generated command
//! dispatches its action.

use std::path::Path;

use serde_json::Value;

use crate::action::{Error, Principal};

/// The wire name of the action whose command takes these options.
pub(crate) const ACTION: &str = "asset_create";

/// The lines `--help` adds for these options.
pub(crate) const HELP: &str = "\nUpload a local file instead of --upload:\n  --file <path>              \
     The file to upload; its own name unless --filename is given.\n  --folder <folder path>     \
     The folder to upload into; the root when absent.\n  --filename <name>          \
     The name to upload the file under.\n";

/// The local-file options of a run.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct FileOptions {
    pub(crate) file: Option<String>,
    pub(crate) folder: Option<String>,
    pub(crate) filename: Option<String>,
}

/// Takes `--file`, `--folder` and `--filename` (each as `--flag value` or `--flag=value`) out of
/// the raw arguments and returns them with the arguments that are left. Without `--file`, nothing
/// is taken: `--folder` and `--filename` are then unknown flags of the action's input, as on every
/// other command.
///
/// # Errors
///
/// `InvalidInput` for one of the three flags without a value or given twice.
pub(crate) fn take(raw: &[String]) -> Result<(Option<FileOptions>, Vec<String>), Error> {
    let has_file = raw
        .iter()
        .any(|argument| argument == "--file" || argument.starts_with("--file="));
    if !has_file {
        return Ok((None, raw.to_vec()));
    }
    let mut options = FileOptions::default();
    let mut rest = Vec::new();
    let mut arguments = raw.iter();
    while let Some(argument) = arguments.next() {
        let (flag, inline) = match argument.split_once('=') {
            Some((flag, value)) => (flag, Some(value.to_owned())),
            None => (argument.as_str(), None),
        };
        let slot = match flag {
            "--file" => &mut options.file,
            "--folder" => &mut options.folder,
            "--filename" => &mut options.filename,
            _ => {
                rest.push(argument.clone());
                continue;
            }
        };
        let field = &flag[2..];
        let Some(value) = inline.or_else(|| arguments.next().cloned()) else {
            return Err(Error::invalid_input(
                &format!("/{field}"),
                "missing",
                format!("{flag} needs a value."),
            ));
        };
        if slot.replace(value).is_some() {
            return Err(Error::invalid_input(
                &format!("/{field}"),
                "type",
                format!("{flag} was given twice."),
            ));
        }
    }
    Ok((Some(options), rest))
}

/// Stages the file of `options` as an upload of `principal` and sets the input's `upload` to it.
///
/// # Errors
///
/// `InvalidInput` for a file that cannot be read, or an input that already names an upload; the
/// errors of `stage_upload`.
pub(crate) async fn stage(
    principal: &Principal,
    options: &FileOptions,
    mut input: Value,
) -> Result<Value, Error> {
    let path = options.file.as_deref().unwrap_or_default();
    if input.get("upload").is_some() {
        return Err(Error::invalid_input(
            "/upload",
            "type",
            "--file and --upload cannot be combined.",
        ));
    }
    let bytes = std::fs::read(path).map_err(|error| {
        Error::invalid_input("/file", "format", format!("{path} cannot be read: {error}"))
    })?;
    let filename = match &options.filename {
        Some(filename) => filename.clone(),
        None => Path::new(path)
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default(),
    };
    let folder = options.folder.as_deref().unwrap_or_default();
    let upload = crate::asset::stage_upload(principal, &filename, folder, bytes.into()).await?;
    if let Value::Object(object) = &mut input {
        object.insert("upload".to_owned(), Value::String(upload.to_string()));
    }
    Ok(input)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn raw(arguments: &[&str]) -> Vec<String> {
        arguments
            .iter()
            .map(|&argument| argument.to_owned())
            .collect()
    }

    #[test]
    fn the_file_options_are_taken_only_with_file() {
        let (options, rest) = take(&raw(&["--as", "a@b.test", "--folder", "images"])).expect("ok");
        assert_eq!(options, None);
        assert_eq!(rest, raw(&["--as", "a@b.test", "--folder", "images"]));

        let (options, rest) = take(&raw(&[
            "--file",
            "/tmp/q.png",
            "--as",
            "a@b.test",
            "--folder=images",
            "--filename",
            "x.png",
        ]))
        .expect("ok");
        assert_eq!(
            options,
            Some(FileOptions {
                file: Some("/tmp/q.png".to_owned()),
                folder: Some("images".to_owned()),
                filename: Some("x.png".to_owned()),
            })
        );
        assert_eq!(rest, raw(&["--as", "a@b.test"]));
    }

    #[test]
    fn a_file_option_without_a_value_or_twice_is_invalid_input() {
        assert!(take(&raw(&["--file"])).is_err());
        assert!(take(&raw(&["--file", "a", "--file", "b"])).is_err());
    }
}
