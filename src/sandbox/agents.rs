//! Process identities from workspace executables and explicit model arguments.
use std::path::Path;

#[cfg(target_os = "linux")]
pub fn detected(state: &crate::state::State) -> Vec<String> {
    detected_identities(state, None).0
}

#[cfg(target_os = "linux")]
pub fn detected_identities(
    state: &crate::state::State,
    assigned: Option<&str>,
) -> (Vec<String>, Vec<String>) {
    use crate::containers::top::container_pids;
    use std::collections::BTreeSet;
    use std::io::Read;

    let Some(init) = state.pid else {
        return Default::default();
    };
    if state.status != crate::Status::Running || state.paused {
        return Default::default();
    }
    let started = crate::linux::start_ticks(init);
    if started.is_none() || state.pid_start.is_some_and(|t| Some(t) != started) {
        return Default::default();
    }
    let mut agents = BTreeSet::new();
    let mut models = BTreeSet::new();
    for pid in container_pids(init, state.cgroup.as_deref()) {
        let dir = std::path::PathBuf::from(format!("/proc/{pid}"));
        let Some(ticks) = crate::linux::start_ticks(pid) else {
            continue;
        };
        let Ok(exe) = std::fs::read_link(dir.join("exe")) else {
            continue;
        };
        let Some(file) = exe.file_name().and_then(|s| s.to_str()) else {
            continue;
        };
        let native = native_agent(&exe, assigned);
        if native.is_none() && !interpreter(file) && !agent_filename(file) {
            continue;
        }
        let mut bytes = Vec::new();
        if let Ok(cmdline) = std::fs::File::open(dir.join("cmdline")) {
            let _ = cmdline.take(8192).read_to_end(&mut bytes);
        }
        let Some((name, model)) = identify(file, native, &bytes, assigned) else {
            continue;
        };
        if crate::linux::start_ticks(pid) == Some(ticks) {
            agents.insert(name.to_owned());
            models.extend(model);
        }
    }
    if crate::linux::start_ticks(init) != started {
        return Default::default();
    }
    (agents.into_iter().collect(), models.into_iter().collect())
}

fn tool<'a>(name: &str, assigned: Option<&'a str>) -> Option<&'a str> {
    let known = match name {
        "codex" => "Codex",
        "claude" => "Claude Code",
        "gemini" => "Gemini CLI",
        "opencode" => "OpenCode",
        "ollama" => "Ollama",
        "vllm" | "vllm.entrypoints.openai.api_server" => "vLLM",
        "llama-cli" | "llama-server" => "llama.cpp",
        "aider" => "Aider",
        "llm" => "LLM",
        "mlx_lm.generate" | "mlx_lm.server" => "MLX LM",
        _ => return assigned.filter(|a| a.eq_ignore_ascii_case(name)),
    };
    Some(known)
}

fn native_agent<'a>(exe: &Path, assigned: Option<&'a str>) -> Option<&'a str> {
    let file = exe.file_name()?.to_str()?;
    if file.starts_with(|c: char| c.is_ascii_digit()) && exe.parent()?.ends_with("claude/versions")
    {
        return Some("Claude Code");
    }
    tool(file, assigned)
}

fn agent_filename(name: &str) -> bool {
    ["-agent", "_agent", "-llm", "_llm"]
        .iter()
        .any(|suffix| name.ends_with(suffix))
}

fn interpreter(file: &str) -> bool {
    matches!(
        file,
        "node" | "nodejs" | "bun" | "bash" | "dash" | "sh" | "ash" | "busybox"
    ) || file
        .strip_prefix("python")
        .is_some_and(|suffix| suffix.bytes().all(|b| b.is_ascii_digit() || b == b'.'))
}

fn script_agent<'a>(script: &str, assigned: Option<&'a str>) -> Option<&'a str> {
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
    if let (Some(name), Some((_, package))) = (assigned, script.rsplit_once("/node_modules/"))
        && package
            .strip_prefix(name)
            .is_some_and(|tail| tail.starts_with('/'))
    {
        return Some(name);
    }
    if path.parent()?.file_name().is_some_and(|p| p == "bin") {
        return tool(path.file_name()?.to_str()?, assigned)
            .or_else(|| tool(path.file_stem()?.to_str()?, assigned));
    }
    let stem = path.file_stem()?.to_str()?;
    assigned.filter(|a| a.eq_ignore_ascii_case(stem))
}

fn identify<'a>(
    file: &'a str,
    native: Option<&'a str>,
    cmdline: &'a [u8],
    assigned: Option<&'a str>,
) -> Option<(&'a str, Option<String>)> {
    // Only complete operands: a truncated value at the read limit is never a model ID.
    let mut args = cmdline
        .split_inclusive(|b| *b == 0)
        .map_while(|arg| std::str::from_utf8(arg.strip_suffix(&[0])?).ok());
    let argv0 = args.next();
    if file == "busybox"
        && !matches!(
            argv0.and_then(|arg| Path::new(arg).file_name()?.to_str()),
            Some("ash" | "sh")
        )
    {
        return None;
    }
    let (recognized, candidate) = if interpreter(file) {
        match args.next()? {
            "-m" if file.starts_with("python") => {
                let module = args.next()?;
                (tool(module, assigned), module)
            }
            script if !script.starts_with('-') => (
                script_agent(script, assigned),
                Path::new(script).file_stem()?.to_str()?,
            ),
            _ => return None,
        }
    } else {
        (native, file)
    };
    let name = recognized.or_else(|| agent_filename(candidate).then_some(candidate))?;
    let model = model_arg(name, args);
    if recognized.is_none() && (model.is_none() || super::parse_agent(name).is_err()) {
        return None;
    }
    Some((name, model))
}

fn model_arg<'a>(name: &str, mut args: impl Iterator<Item = &'a str>) -> Option<String> {
    let mut arg = args.next()?;
    let positional = (name == "Ollama" && arg == "run") || (name == "vLLM" && arg == "serve");
    if positional {
        arg = args.next()?;
    } else if name == "Ollama" {
        return None;
    }
    loop {
        let value = match arg {
            "--model" | "--model-id" | "--llm-model" | "-m" => args.next()?,
            "exec" if name == "Codex" => {
                arg = args.next()?;
                continue;
            }
            "run" if name == "OpenCode" => {
                arg = args.next()?;
                continue;
            }
            "--verbose" => {
                arg = args.next()?;
                continue;
            }
            "--sandbox" | "--profile" | "--cd" if name == "Codex" => {
                args.next()?;
                arg = args.next()?;
                continue;
            }
            _ if positional && !arg.starts_with('-') => arg,
            _ => arg
                .strip_prefix("--model=")
                .or_else(|| arg.strip_prefix("--model-id="))
                .or_else(|| arg.strip_prefix("--llm-model="))?,
        };
        if value.starts_with('-') || value.trim().is_empty() {
            return None;
        }
        let id = if name == "llama.cpp" {
            Path::new(value).file_name()?.to_str()?
        } else {
            value
        };
        return super::parse_model(id).ok();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn seen<'a>(
        exe: &'a str,
        args: &'a [u8],
        assigned: Option<&'a str>,
    ) -> Option<(&'a str, Option<String>)> {
        let path = Path::new(exe);
        identify(
            path.file_name()?.to_str()?,
            native_agent(path, assigned),
            args,
            assigned,
        )
    }
    #[test]
    fn reads_model_identifiers_without_a_catalog() {
        for (exe, args, assigned, agent, model) in [
            (
                "/bin/our-agent",
                b"our-agent\0--model-id=private/new:q4\0".as_slice(),
                None,
                "our-agent",
                "private/new:q4",
            ),
            (
                "/bin/busybox",
                b"/bin/sh\0/tmp/lab-agent\0--model\0test/lab-v1\0",
                None,
                "lab-agent",
                "test/lab-v1",
            ),
            (
                "/bin/codex",
                b"codex\0--profile\0work\0exec\0--model\0org/model\0",
                None,
                "Codex",
                "org/model",
            ),
            (
                "/bin/python3",
                b"python\0/usr/bin/mlx_lm.generate\0--model\0org/mlx\0",
                None,
                "MLX LM",
                "org/mlx",
            ),
            (
                "/bin/ollama",
                b"ollama\0run\0local/lab:27b-q4\0hello\0".as_slice(),
                None,
                "Ollama",
                "local/lab:27b-q4",
            ),
            (
                "/bin/python3.12",
                b"python\0-m\0vllm.entrypoints.openai.api_server\0--model\0team/new.7\0",
                None,
                "vLLM",
                "team/new.7",
            ),
            (
                "/bin/python3",
                b"python\0/usr/bin/vllm\0serve\0acme/new\0",
                None,
                "vLLM",
                "acme/new",
            ),
            (
                "/bin/llama-server",
                b"llama-server\0-m\0/private/weights/custom.gguf\0",
                None,
                "llama.cpp",
                "custom.gguf",
            ),
            (
                "/bin/new-tool",
                b"new-tool\0--model=vendor/next:beta\0",
                Some("New-Tool"),
                "New-Tool",
                "vendor/next:beta",
            ),
            (
                "/bin/node",
                b"node\0/a/node_modules/@lab/tool/cli.js\0--model\0team/future\0",
                Some("@lab/tool"),
                "@lab/tool",
                "team/future",
            ),
        ] {
            assert_eq!(seen(exe, args, assigned), Some((agent, Some(model.into()))));
        }
    }
    #[test]
    fn does_not_classify_prompts_unrelated_tools_or_partial_arguments() {
        assert_eq!(
            seen("/bin/claude", b"claude\0--\0--model\0secret\0", None),
            Some(("Claude Code", None))
        );
        assert_eq!(
            seen("/opt/claude/versions/2.1.0", b"", None),
            Some(("Claude Code", None))
        );
        assert_eq!(
            seen("/bin/codex", b"codex\0fix this\0--model\0private\0", None),
            Some(("Codex", None))
        );
        assert_eq!(
            seen("/bin/codex", b"codex\0--model\0partial", None),
            Some(("Codex", None))
        );
        assert_eq!(
            seen(
                "/bin/node",
                b"node\0/usr/lib/node_modules/@google/gemini-cli/dist/index.js\0",
                None
            ),
            Some(("Gemini CLI", None))
        );
        for (exe, args) in [
            ("/bin/other", b"other\0--model=x\0".as_slice()),
            ("/bin/node", b"node\0-e\0codex\0"),
            (
                "/bin/helper-agent",
                b"helper-agent\0write a prompt\0--model=x\0",
            ),
            ("/bin/busybox", b"cat\0/tmp/lab-agent\0--model=x\0"),
            ("/bin/node", b"node\0/project/claude-helper.js\0"),
        ] {
            assert!(seen(exe, args, None).is_none());
        }
    }
}
