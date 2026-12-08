//! Sandbox metadata and the local CLI operations used by the two dashboards.

#[cfg(any(target_os = "linux", test))]
mod agents;
#[cfg(target_os = "linux")]
pub use agents::{detected, detected_identities};

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

pub const LABEL: &str = "io.podbag.sandbox";
pub const AGENT_LABEL: &str = "io.podbag.sandbox.agent";
pub const MODEL_LABEL: &str = "io.podbag.sandbox.model";
pub const IMAGE_LABEL: &str = "io.podbag.sandbox.base-image";
pub const REPO_LABEL: &str = "io.podbag.sandbox.git.repo";
pub const REF_LABEL: &str = "io.podbag.sandbox.git.ref";
pub const COMMIT_LABEL: &str = "io.podbag.sandbox.git.commit";

pub const DEFAULT_IMAGE: &str = "python:3.13-alpine";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Branches {
    pub current: Option<String>,
    pub names: Vec<String>,
}

impl Branches {
    /// Offer the current branch first and keep HEAD available in a detached checkout.
    pub fn choices(&self) -> impl Iterator<Item = &str> {
        let current = self.current.as_deref().unwrap_or("HEAD");
        std::iter::once(current).chain(
            self.names
                .iter()
                .map(String::as_str)
                .filter(move |&name| name != current),
        )
    }

    pub fn git_ref(branch: &str) -> String {
        if branch == "HEAD" {
            "HEAD".into()
        } else {
            format!("refs/heads/{branch}")
        }
    }
}

pub fn branch_name(reference: &str) -> &str {
    reference.strip_prefix("refs/heads/").unwrap_or(reference)
}

pub fn suggested_name(reference: &str, entries: &[Summary]) -> String {
    let suffix = branch_name(reference)
        .split(|ch: char| !ch.is_ascii_alphanumeric())
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join("-")
        .to_ascii_lowercase();
    let suffix = suffix.get(..36).unwrap_or(&suffix).trim_end_matches('-');
    let base = format!("git-{}", if suffix.is_empty() { "sandbox" } else { suffix });
    let mut name = base.clone();
    let mut sequence = 2;
    while entries.iter().any(|entry| entry.name == name) {
        name = format!("{base}-{sequence}");
        sequence += 1;
    }
    name
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Summary {
    pub id: String,
    pub name: String,
    pub image: String,
    pub status: Status,
    pub git: Option<GitSource>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub assigned_agent: Option<String>,
    #[serde(default)]
    pub detected_agents: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub assigned_model: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub detected_models: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GitSource {
    pub repo: String,
    pub reference: String,
    pub commit: String,
}

impl GitSource {
    pub fn short_commit(&self) -> &str {
        self.commit.get(..12).unwrap_or(&self.commit)
    }

    pub fn display_ref(&self) -> &str {
        if self.reference.is_empty() {
            self.short_commit()
        } else {
            branch_name(&self.reference)
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    Created,
    Running,
    Paused,
    Stopped,
}

impl Status {
    pub fn name(self) -> &'static str {
        match self {
            Self::Created => "created",
            Self::Running => "running",
            Self::Paused => "paused",
            Self::Stopped => "stopped",
        }
    }

    pub fn active(self) -> bool {
        matches!(self, Self::Running | Self::Paused)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GitCreate {
    pub assigned_model: Option<String>,
    pub name: String,
    pub assigned_agent: Option<String>,
    pub image: String,
    pub repo: PathBuf,
    pub reference: String,
}

pub fn parse_agent(value: &str) -> Result<String, String> {
    parse_identity(value).ok_or_else(|| "Enter a printable agent name of 1–256 characters.".into())
}

pub fn parse_model(value: &str) -> Result<String, String> {
    parse_identity(value).ok_or_else(|| "Enter a printable model ID of 1–256 characters.".into())
}

fn parse_identity(value: &str) -> Option<String> {
    let name = value.trim_matches(' ');
    (!name.is_empty() && name.chars().count() <= 256 && name.chars().all(|c| {
        !c.is_control() && !matches!(c, '\u{061c}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}')
    })).then(|| name.to_owned())
}

impl GitCreate {
    pub fn validate(&self) -> Result<(), String> {
        if self.name.trim().is_empty() || self.image.trim().is_empty() {
            return Err("Enter a sandbox name and runtime image.".into());
        }
        if let Some(agent) = &self.assigned_agent {
            parse_agent(agent)?;
        }
        if let Some(model) = &self.assigned_model {
            parse_model(model)?;
        }
        if !self.repo.is_absolute() {
            return Err("Enter an absolute path to the Git repository.".into());
        }
        Ok(())
    }

    pub fn revision(&self) -> &str {
        let reference = self.reference.trim();
        if reference.is_empty() {
            "HEAD"
        } else {
            reference
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    Start,
    Stop,
    Remove,
    SavePatch(PathBuf),
}

fn checked(output: Output) -> Result<Vec<u8>, String> {
    if output.status.success() {
        return Ok(output.stdout);
    }
    let error = String::from_utf8_lossy(&output.stderr);
    let output_text = String::from_utf8_lossy(&output.stdout);
    let text = format!("{}{}", error, output_text);
    let text = text.trim();
    if text.is_empty() {
        Err(format!("Sandbox command ended with {}", output.status))
    } else {
        Err(text.to_owned())
    }
}

pub fn list(program: &Path) -> Result<Vec<Summary>, String> {
    let output = Command::new(program)
        .args(["sandbox", "list", "--json"])
        .output()
        .map_err(|e| e.to_string())?;
    serde_json::from_slice(&checked(output)?).map_err(|e| format!("Cannot read sandbox list. {e}"))
}

pub fn branches(program: &Path, repo: &Path) -> Result<Branches, String> {
    let output = Command::new(program)
        .args(["sandbox", "branches", "--json", "--repo"])
        .arg(repo)
        .output()
        .map_err(|e| e.to_string())?;
    serde_json::from_slice(&checked(output)?).map_err(|e| format!("Cannot read Git branches. {e}"))
}

pub fn create(program: &Path, spec: &GitCreate) -> Result<(), String> {
    spec.validate()?;
    let mut cmd = Command::new(program);
    cmd.args([
        "sandbox",
        "create",
        "--name",
        spec.name.trim(),
        "--image",
        spec.image.trim(),
        "--repo",
    ])
    .arg(&spec.repo)
    .arg(format!("--ref={}", spec.revision()));
    if let Some(agent) = &spec.assigned_agent {
        cmd.arg(format!("--agent={}", agent.trim()));
    }
    if let Some(model) = &spec.assigned_model {
        cmd.arg(format!("--model={model}"));
    }
    let output = cmd.output().map_err(|e| e.to_string())?;
    checked(output).map(drop)
}

pub fn act(program: &Path, id: &str, action: &Action) -> Result<(), String> {
    let verb = match action {
        Action::Start => "start",
        Action::Stop => "stop",
        Action::Remove => "rm",
        Action::SavePatch(path) => return save_patch(program, id, path),
    };
    let output = Command::new(program)
        .args(["sandbox", verb, "--", id])
        .output()
        .map_err(|e| e.to_string())?;
    checked(output).map(drop)
}

fn save_patch(program: &Path, id: &str, path: &Path) -> Result<(), String> {
    let directory = path
        .parent()
        .filter(|_| path.is_absolute() && path.file_name().is_some())
        .ok_or("Enter an absolute path to a new patch file.")?;
    let file = tempfile::NamedTempFile::new_in(directory).map_err(|e| e.to_string())?;
    let output = Command::new(program)
        .args(["sandbox", "patch", "--", id])
        .stdout(Stdio::from(file.reopen().map_err(|e| e.to_string())?))
        .output()
        .map_err(|e| e.to_string())?;
    checked(output)?;
    file.persist_noclobber(path)
        .map_err(|e| e.error.to_string())?;
    Ok(())
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn old_lists_and_unassigned_workspaces_have_no_agent_identity() {
        let old =
            r#"{"id":"one","name":"codex","image":"claude:local","status":"running","git":null}"#;
        let row: Summary = serde_json::from_str(old).unwrap();
        assert!(row.assigned_agent.is_none() && row.detected_agents.is_empty());
        assert_eq!(parse_agent("  Claude Code ").unwrap(), "Claude Code");
        assert!(parse_agent("Codex\nfoo").is_err());
    }

    #[test]
    fn patch_export_publishes_a_new_file_only_on_success() {
        let tmp = tempfile::tempdir().unwrap();
        let program = tmp.path().join("podbag");
        let patch = tmp.path().join("feature.patch");
        std::fs::write(
            &program,
            "#!/bin/sh\nprintf 'base-commit: abc\\n\\n'\n[ \"$4\" != failed ]\n",
        )
        .unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o700)).unwrap();
        let action = Action::SavePatch(patch.clone());

        assert!(act(&program, "failed", &action).is_err());
        assert!(!patch.exists());
        act(&program, "good", &action).unwrap();
        assert_eq!(std::fs::read(&patch).unwrap(), b"base-commit: abc\n\n");
        assert!(act(&program, "another", &action).is_err());
        assert_eq!(std::fs::read(&patch).unwrap(), b"base-commit: abc\n\n");
    }
}
