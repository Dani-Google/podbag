//! A stdio MCP server scoped to one repository or an existing sandbox.
use super::{git, lookup, lookup_with_config, summaries};
use crate::args::SandboxMcpArgs;
use podbag::sandbox::{DEFAULT_IMAGE, REPO_LABEL};
use rmcp::handler::server::{router::tool::ToolRouter, wrapper::Parameters};
use rmcp::model::{CallToolResult, ContentBlock, Implementation, ServerCapabilities, ServerConfig};
use rmcp::service::RequestContext;
use rmcp::{RoleServer, ServerHandler, ServiceExt, schemars, tool, tool_handler, tool_router};
use serde::Deserialize;
use serde_json::json;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use tokio::io::{AsyncRead, AsyncReadExt};

#[derive(Clone)]
enum Scope {
    Sandbox(String),
    Repository {
        root: PathBuf,
        image: String,
        agent: Option<String>,
    },
}

#[derive(Clone)]
struct Server {
    scope: Scope,
    program: PathBuf,
    tool_router: ToolRouter<Self>,
}

#[derive(Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
struct Target {
    /// Sandbox name or full ID from sandbox_list. Optional for a single-sandbox connection.
    sandbox: Option<String>,
}

#[derive(Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
struct Exec {
    /// Sandbox name or full ID. Optional for a single-sandbox connection.
    sandbox: Option<String>,
    /// Executable followed by its arguments. Runs in /workspace.
    argv: Vec<String>,
}

#[derive(Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
struct Create {
    /// Model ID reported by the caller, if known.
    model: Option<String>,
    /// Unique workspace name.
    name: String,
    /// Local branch, tag or commit. Defaults to HEAD.
    reference: Option<String>,
}

pub(super) fn run(args: SandboxMcpArgs) -> Result<(), Box<dyn std::error::Error>> {
    let mut tool_router = Server::tool_router();
    let scope = if let Some(repo) = args.repo {
        let root = git::repository(Path::new(&repo))?;
        git::branches(&root)?;
        Scope::Repository {
            root,
            image: args.image.unwrap_or_else(|| DEFAULT_IMAGE.into()),
            agent: args.agent,
        }
    } else {
        let handle = lookup(
            args.sandbox
                .as_deref()
                .ok_or("select a sandbox or repository")?,
        )?;
        for tool in ["sandbox_branches", "sandbox_create"] {
            tool_router.remove_route(tool);
        }
        Scope::Sandbox(handle.id().to_owned())
    };
    if args.check {
        return Ok(());
    }
    let server = Server {
        scope,
        program: std::env::current_exe()?,
        tool_router,
    };
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(async {
            server
                .serve(rmcp::transport::stdio_pipes())
                .await?
                .waiting()
                .await?;
            Ok(())
        })
}

impl Server {
    fn includes(&self, id: &str, repo: Option<&str>) -> bool {
        match &self.scope {
            Scope::Sandbox(bound) => id == bound,
            Scope::Repository { root, .. } => repo.is_some_and(|p| Path::new(p) == root),
        }
    }

    fn id(&self, target: Option<&str>) -> Result<String, String> {
        let target = match (&self.scope, target) {
            (Scope::Sandbox(id), None) => id.as_str(),
            (_, Some(target)) => target,
            _ => return Err("Choose a sandbox from sandbox_list.".into()),
        };
        let outside = "Sandbox is outside this connection or no longer exists.";
        let (handle, spec) = lookup_with_config(target).map_err(|_| outside.to_owned())?;
        if (target == handle.id() || target == spec.name)
            && self.includes(handle.id(), spec.labels.get(REPO_LABEL).map(String::as_str))
        {
            Ok(handle.id().to_owned())
        } else {
            Err(outside.into())
        }
    }

    fn command(&self, verb: &str) -> tokio::process::Command {
        let mut cmd = tokio::process::Command::new(&self.program);
        cmd.args(["sandbox", verb])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        cmd
    }

    async fn action(&self, verb: &str, target: Target) -> Result<CallToolResult, String> {
        let id = self.id(target.sandbox.as_deref())?;
        let mut cmd = self.command(verb);
        cmd.arg(&id);
        let out = capture(cmd).await?;
        out.check()?;
        Ok(CallToolResult::structured(json!({"id":id, "action":verb})))
    }
}

#[tool_router]
impl Server {
    #[tool(
        description = "List workspaces visible to this connection, including branch, agent and status.",
        annotations(read_only_hint = true)
    )]
    fn sandbox_list(&self) -> Result<CallToolResult, String> {
        let rows = summaries(|id, repo| self.includes(id, repo)).map_err(|e| e.to_string())?;
        Ok(CallToolResult::structured(json!({"sandboxes": rows})))
    }

    #[tool(
        description = "List local branches in the configured Git repository.",
        annotations(read_only_hint = true)
    )]
    fn sandbox_branches(&self) -> Result<CallToolResult, String> {
        let Scope::Repository { root, .. } = &self.scope else {
            return Err("Repository connection required.".into());
        };
        let branches = git::branches(root).map_err(|e| e.to_string())?;
        Ok(CallToolResult::structured(json!(branches)))
    }

    #[tool(
        description = "Create an isolated workspace at a Git revision using the configured image. Network access is off."
    )]
    async fn sandbox_create(
        &self,
        Parameters(p): Parameters<Create>,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, String> {
        let Scope::Repository { root, image, agent } = &self.scope else {
            return Err("Repository connection required.".into());
        };
        let mut cmd = self.command("create");
        cmd.arg(format!("--name={}", p.name))
            .arg(format!("--image={image}"))
            .arg("--repo")
            .arg(root);
        if let Some(reference) = p.reference {
            cmd.arg(format!("--ref={reference}"));
        }
        if let Some(model) = p.model {
            cmd.arg(format!("--model={}", podbag::sandbox::parse_model(&model)?));
        }
        let client = context.client_info().and_then(|info| {
            if let Some(title) = info
                .title
                .as_deref()
                .and_then(|text| podbag::sandbox::parse_agent(text).ok())
            {
                return Some(title);
            }
            let name = match info.name.to_ascii_lowercase().as_str() {
                "codex" | "codex-mcp-client" => "Codex",
                "claude-code" | "claude code" | "claude-ai" => "Claude Code",
                "gemini-cli" | "gemini-cli-mcp-client" => "Gemini CLI",
                "opencode" => "OpenCode",
                _ => &info.name,
            };
            podbag::sandbox::parse_agent(name).ok()
        });
        if let Some(agent) = agent.as_ref().or(client.as_ref()) {
            cmd.arg(format!("--agent={agent}"));
        }
        let out = capture(cmd).await?;
        out.check()?;
        Ok(CallToolResult::structured(
            json!({"id":out.stdout.text().trim(),"name":p.name}),
        ))
    }

    #[tool(
        description = "Run argv in the sandbox workspace. Returns the exit code, stdout and stderr."
    )]
    async fn sandbox_exec(
        &self,
        Parameters(p): Parameters<Exec>,
    ) -> Result<CallToolResult, String> {
        if p.argv.first().is_none_or(String::is_empty) {
            return Err("argv needs an executable.".into());
        }
        let mut cmd = self.command("exec");
        cmd.arg(self.id(p.sandbox.as_deref())?)
            .arg("--")
            .args(p.argv);
        let out = capture(cmd).await?;
        let value = json!({"exit_code":out.code, "stdout":out.stdout.text(), "stderr":out.stderr.text(),
            "stdout_truncated":out.stdout.truncated, "stderr_truncated":out.stderr.truncated});
        Ok(if out.code == Some(0) {
            CallToolResult::structured(value)
        } else {
            CallToolResult::structured_error(value)
        })
    }

    #[tool(
        description = "Read the complete Git patch against the pinned commit.",
        annotations(read_only_hint = true)
    )]
    async fn sandbox_patch(
        &self,
        Parameters(p): Parameters<Target>,
    ) -> Result<CallToolResult, String> {
        let id = self.id(p.sandbox.as_deref())?;
        let mut cmd = self.command("patch");
        cmd.arg(&id);
        let out = capture(cmd).await?;
        out.check()?;
        if out.stdout.truncated {
            return Err(format!(
                "Patch exceeds 64 KiB. Save the complete patch with podbag sandbox patch {id}."
            ));
        }
        let patch = String::from_utf8(out.stdout.bytes)
            .map_err(|_| format!("Patch is not UTF-8. Use podbag sandbox patch {id}."))?;
        Ok(CallToolResult::success(vec![ContentBlock::text(patch)]))
    }

    #[tool(description = "Start a stopped workspace.")]
    async fn sandbox_start(
        &self,
        Parameters(p): Parameters<Target>,
    ) -> Result<CallToolResult, String> {
        self.action("start", p).await
    }

    #[tool(description = "Stop a workspace and keep its files.")]
    async fn sandbox_stop(
        &self,
        Parameters(p): Parameters<Target>,
    ) -> Result<CallToolResult, String> {
        self.action("stop", p).await
    }

    #[tool(
        description = "Permanently remove a stopped workspace and its private files.",
        annotations(destructive_hint = true)
    )]
    async fn sandbox_remove(
        &self,
        Parameters(p): Parameters<Target>,
    ) -> Result<CallToolResult, String> {
        self.action("rm", p).await
    }
}

#[tool_handler(router = self.tool_router)]
impl ServerHandler for Server {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(Implementation::new("podbag-sandbox", env!("CARGO_PKG_VERSION")))
            .with_instructions("Use sandbox_list to find available workspaces. Read sandbox_patch before removing a Git workspace.")
    }
}

// Drain both pipes to EOF even after the display limit so verbose programs can finish.
struct Stream {
    bytes: Vec<u8>,
    truncated: bool,
}
impl Stream {
    fn text(&self) -> std::borrow::Cow<'_, str> {
        String::from_utf8_lossy(&self.bytes)
    }
}
async fn drain(mut pipe: impl AsyncRead + Unpin) -> std::io::Result<Stream> {
    const LIMIT: usize = 64 * 1024;
    let mut stream = Stream {
        bytes: Vec::new(),
        truncated: false,
    };
    let mut buf = [0u8; 8192];
    loop {
        let n = pipe.read(&mut buf).await?;
        if n == 0 {
            return Ok(stream);
        }
        let keep = n.min(LIMIT - stream.bytes.len());
        stream.bytes.extend_from_slice(&buf[..keep]);
        stream.truncated |= keep < n;
    }
}

struct Output {
    code: Option<i32>,
    stdout: Stream,
    stderr: Stream,
}
impl Output {
    fn check(&self) -> Result<(), String> {
        if self.code == Some(0) {
            return Ok(());
        }
        Err(format!(
            "Podbag exited with {:?}: {}",
            self.code,
            self.stderr.text().trim()
        ))
    }
}
async fn capture(mut cmd: tokio::process::Command) -> Result<Output, String> {
    let mut child = cmd.spawn().map_err(|e| e.to_string())?;
    let stdout = child.stdout.take().expect("piped stdout");
    let stderr = child.stderr.take().expect("piped stderr");
    let (stdout, stderr, status) =
        tokio::try_join!(drain(stdout), drain(stderr), child.wait()).map_err(|e| e.to_string())?;
    Ok(Output {
        code: status.code(),
        stdout,
        stderr,
    })
}
