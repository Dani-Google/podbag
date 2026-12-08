//! Host client arguments for a single Podbag MCP session.
use std::path::Path;

use serde_json::{Value, json};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Client {
    Codex,
    Claude,
}

#[derive(Clone, Debug)]
pub enum Target {
    Workspace { name: String, id: String },
    Repository(String),
}

impl Target {
    fn binding(&self) -> (&str, &str) {
        match self {
            Self::Workspace { id, .. } => ("--sandbox", id),
            Self::Repository(path) => ("--repo", path),
        }
    }

    pub(crate) fn check(&self, program: &Path) -> Result<(), String> {
        let (flag, value) = self.binding();
        let output = std::process::Command::new(program)
            .args(["sandbox", "mcp", "--check", flag, value])
            .output()
            .map_err(|e| format!("{}: {e}", program.display()))?;
        if output.status.success() {
            return Ok(());
        }
        let error = String::from_utf8_lossy(&output.stderr);
        if error.contains("unrecognized subcommand 'mcp'")
            || error.contains("unexpected argument '--check'")
        {
            return Err(
                "Update the Podbag CLI and engine to a version with sandbox MCP support.".into(),
            );
        }
        if error.trim().is_empty() {
            Err(format!("Podbag MCP check exited with {}.", output.status))
        } else {
            Err(error.trim().to_owned())
        }
    }

    fn server(&self, program: &Path) -> Value {
        let (flag, value) = self.binding();
        json!({"type": "stdio", "command": program.to_string_lossy(), "args": ["sandbox", "mcp", flag, value]})
    }

    fn name(&self) -> String {
        match self {
            Self::Workspace { name, .. } => format!("podbag-{name}"),
            Self::Repository(path) => {
                let digest = podbag::image::registry::sha256_hex(path.as_bytes());
                format!("podbag-repo-{}", &digest[..12])
            }
        }
    }

    pub fn stdio_settings(&self, program: &Path) -> String {
        serde_json::to_string_pretty(&self.server(program)).expect("JSON settings")
    }

    pub fn settings(&self, client: Client, program: &Path) -> String {
        let server = self.server(program);
        let name = self.name();
        match client {
            Client::Codex => format!(
                "[mcp_servers.{}]\ncommand = {}\nargs = {}",
                json!(name),
                server["command"],
                server["args"]
            ),
            Client::Claude => serde_json::to_string_pretty(&json!({"mcpServers": {name: server}}))
                .expect("JSON settings"),
        }
    }

    pub fn launch_args(&self, client: Client, program: &Path) -> Vec<String> {
        let server = self.server(program);
        match client {
            Client::Codex => vec![
                "codex".into(),
                "-c".into(),
                format!(
                    "mcp_servers.podbag_sandbox={{command={},args={}}}",
                    server["command"], server["args"]
                ),
            ],
            Client::Claude => vec![
                "claude".into(),
                "--mcp-config".into(),
                json!({"mcpServers": {"podbag_sandbox": server}}).to_string(),
            ],
        }
    }
}
