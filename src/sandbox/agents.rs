//! Identify known agent executables inside a workspace. Only product names leave the engine.

#[cfg(target_os = "linux")]
pub fn detected(state: &crate::state::State) -> Vec<String> {
    use crate::containers::top::container_pids;
    use std::collections::BTreeSet;
    use std::io::Read;

    let Some(init) = state.pid else {
        return Vec::new();
    };
    if state.status != crate::Status::Running || state.paused {
        return Vec::new();
    }
    let started = crate::linux::start_ticks(init);
    if started.is_none() || state.pid_start.is_some_and(|ticks| Some(ticks) != started) {
        return Vec::new();
    }
    let mut found = BTreeSet::new();
    for pid in container_pids(init, state.cgroup.as_deref()) {
        let dir = std::path::PathBuf::from(format!("/proc/{pid}"));
        let Ok(exe) = std::fs::read_link(dir.join("exe")) else {
            continue;
        };
        let Some(exe) = exe.to_str() else { continue };
        let agent = if matches!(exe.rsplit('/').next(), Some("node" | "nodejs" | "bun")) {
            let mut args = Vec::new();
            if let Ok(file) = std::fs::File::open(dir.join("cmdline")) {
                let _ = file.take(4096).read_to_end(&mut args);
            }
            // Only the script operand is relevant. User prompts can follow it.
            let mut args = args.split_inclusive(|&byte| byte == 0);
            let script = args
                .nth(1)
                .and_then(|arg| arg.strip_suffix(&[0]))
                .and_then(|arg| std::str::from_utf8(arg).ok());
            script.and_then(script_agent)
        } else {
            native_agent(exe)
        };
        if let Some(name) = agent {
            found.insert(name.to_owned());
        }
    }
    if crate::linux::start_ticks(init) == started {
        found.into_iter().collect()
    } else {
        Vec::new()
    }
}

fn native_agent(exe: &str) -> Option<&'static str> {
    let path = std::path::Path::new(exe);
    match path.file_name()?.to_str()? {
        "codex" => Some("Codex"),
        "claude" => Some("Claude Code"),
        "gemini" => Some("Gemini CLI"),
        "opencode" => Some("OpenCode"),
        version
            if version.starts_with(|ch: char| ch.is_ascii_digit())
                && path.parent()?.ends_with("claude/versions") =>
        {
            Some("Claude Code")
        }
        _ => None,
    }
}

fn script_agent(script: &str) -> Option<&'static str> {
    use std::path::Path;
    let path = Path::new(script);
    for (entry, name) in [
        ("@openai/codex/bin/codex.js", "Codex"),
        ("@anthropic-ai/claude-code/cli.js", "Claude Code"),
        ("@google/gemini-cli/dist/index.js", "Gemini CLI"),
    ] {
        if path.ends_with(entry) {
            return Some(name);
        }
    }
    // Package managers also start Node with a bin symlink as its script operand.
    if path.parent()?.file_name()? == "bin" {
        native_agent(script)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identifies_launchers_without_searching_user_arguments() {
        assert_eq!(native_agent("/usr/bin/codex"), Some("Codex"));
        assert_eq!(
            native_agent("/data/claude/versions/2.1.0"),
            Some("Claude Code")
        );
        assert_eq!(native_agent("/bin/sh"), None);
        assert_eq!(
            script_agent("/node_modules/@google/gemini-cli/dist/index.js"),
            Some("Gemini CLI")
        );
        assert_eq!(script_agent("/usr/local/bin/claude"), Some("Claude Code"));
        assert_eq!(script_agent("/project/claude-helper.js"), None);
        assert_eq!(script_agent("-e"), None);
    }
}
