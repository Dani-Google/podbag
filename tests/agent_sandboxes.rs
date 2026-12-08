#![cfg(target_os = "linux")]
mod common;

use common::*;
use std::fs;
use std::io::{Cursor, Read};
use std::process::{Command, Output};

fn ok(output: &Output) -> String {
    assert!(output.status.success(), "{}", stderr(output));
    stdout(output)
}

fn import_image(sb: &Sandbox) {
    let image_archive = sb.tmp.path().join("alpine.tar");
    ok(&Command::new("tar")
        .args(["-C", &rootfs(), "-cf"])
        .arg(&image_archive)
        .arg(".")
        .output()
        .unwrap());
    ok(&sb
        .podbag()
        .args(["image", "import"])
        .arg(&image_archive)
        .arg("sandbox-fixture:local")
        .output()
        .unwrap());
}

#[test]
fn independent_sandboxes_stream_commands_export_changes_and_remove_resources() {
    let sb = Sandbox::with_env("PODBAG_AGENT_FIXTURE_SECRET", "host-only");
    let workspace = sb.tmp.path().join("source");
    fs::create_dir(&workspace).unwrap();
    fs::write(workspace.join("input"), "source\n").unwrap();
    fs::write(sb.tmp.path().join("outside"), "outside\n").unwrap();
    std::os::unix::fs::symlink("../outside", workspace.join("external")).unwrap();

    import_image(&sb);
    let sandbox = |args: &[&str]| sb.podbag().arg("sandbox").args(args).output().unwrap();
    for name in ["agent-one", "agent-two"] {
        let mut args = vec![
            "create",
            "--name",
            name,
            "--image",
            "sandbox-fixture:local",
            "--workspace",
            workspace.to_str().unwrap(),
        ];
        if name == "agent-one" {
            args.extend(["--agent", "Claude Code", "--model", "provider/private:v2"]);
        }
        ok(&sandbox(&args));
    }
    let listed: Vec<podbag::sandbox::Summary> =
        serde_json::from_str(&ok(&sandbox(&["list", "--json"]))).unwrap();
    assert_eq!(listed.len(), 2);
    assert!(listed.iter().all(|s| s.git.is_none()));
    assert_eq!(listed[0].assigned_agent.as_deref(), Some("Claude Code"));
    assert_eq!(
        listed[0].assigned_model.as_deref(),
        Some("provider/private:v2")
    );
    assert!(listed[0].detected_models.is_empty());
    assert_eq!(listed[1].assigned_agent, None);
    assert!(listed.iter().all(|s| s.detected_agents.is_empty()));

    // A fixture with a known executable name exercises the real engine's process lookup.
    ok(&sandbox(&[
        "exec",
        "agent-one",
        "--",
        "sh",
        "-ec",
        "cp /bin/busybox /tmp/codex; ln -s /tmp/codex /tmp/sleep",
    ]));
    let mut worker = sb
        .podbag()
        .args(["sandbox", "exec", "agent-one", "--", "/tmp/sleep", "45"])
        .spawn()
        .unwrap();
    ok(&sandbox(&[
        "exec",
        "agent-two",
        "--",
        "sh",
        "-ec",
        "echo 'while test ! -f /tmp/finish; do sleep 1; done' > /tmp/future-agent",
    ]));
    let mut custom = sb
        .podbag()
        .args([
            "sandbox",
            "exec",
            "agent-two",
            "--",
            "/bin/sh",
            "/tmp/future-agent",
            "--model",
            "private/next:local",
        ])
        .spawn()
        .unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(6);
    loop {
        let rows: Vec<podbag::sandbox::Summary> =
            serde_json::from_str(&ok(&sandbox(&["list", "--json"]))).unwrap();
        assert!(rows[0].detected_models.is_empty());
        if rows[0].detected_agents == ["Codex"]
            && rows[1].detected_agents == ["future-agent"]
            && rows[1].detected_models == ["private/next:local"]
        {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "missing sandbox process or model: {rows:?}"
        );
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    ok(&sandbox(&[
        "exec",
        "agent-one",
        "--",
        "pkill",
        "-f",
        "^/tmp/sleep 45$",
    ]));
    let _ = worker.wait().unwrap();
    ok(&sandbox(&[
        "exec",
        "agent-two",
        "--",
        "touch",
        "/tmp/finish",
    ]));
    assert!(custom.wait().unwrap().success());
    let command = sandbox(&[
        "exec",
        "agent-one",
        "--",
        "sh",
        "-ec",
        r#"test "$PWD" = /workspace
test "$(cat input)" = source
test -L external && test ! -e external
test -z "${PODBAG_AGENT_FIXTURE_SECRET:-}"
routes4=$(ip route show default)
routes6=$(ip -6 route show default)
test -z "$routes4$routes6"
for interface in /sys/class/net/*; do
    test "${interface##*/}" = lo || test "$(cat "$interface/operstate")" != up
done
grep -q '^CapEff:[[:space:]]*0000000000000000$' /proc/self/status
grep -q '^NoNewPrivs:[[:space:]]*1$' /proc/self/status
test "$(cat /sys/fs/cgroup/memory.max)" = 1073741824
test "$(cat /sys/fs/cgroup/cpu.max)" = '100000 100000'
test "$(cat /sys/fs/cgroup/pids.max)" = 256
printf 'changed\n' > input
printf 'working\n'
printf 'diagnostic\n' >&2
exit 17"#,
    ]);
    assert_eq!(command.status.code(), Some(17), "{}", stderr(&command));
    assert_eq!(stdout(&command).trim(), "working");
    assert!(stderr(&command).contains("diagnostic"));
    assert_eq!(
        ok(&sandbox(&["exec", "agent-two", "--", "cat", "input"])).trim(),
        "source"
    );
    assert_eq!(
        fs::read_to_string(workspace.join("input")).unwrap(),
        "source\n"
    );

    let rows: Vec<podbag::sandbox::Summary> =
        serde_json::from_str(&ok(&sandbox(&["list", "--json"]))).unwrap();
    assert!(
        rows.iter()
            .all(|row| row.detected_agents.is_empty() && row.detected_models.is_empty())
    );
    ok(&sandbox(&["stop", "agent-one"]));
    let stopped: Vec<podbag::sandbox::Summary> =
        serde_json::from_str(&ok(&sandbox(&["list", "--json"]))).unwrap();
    assert_eq!(stopped[0].assigned_agent.as_deref(), Some("Claude Code"));
    assert!(stopped[0].detected_agents.is_empty());
    let export = sandbox(&["export", "agent-one"]);
    assert!(export.status.success(), "{}", stderr(&export));
    let mut archive = tar::Archive::new(Cursor::new(export.stdout));
    let mut entry = archive
        .entries()
        .unwrap()
        .map(|entry| entry.unwrap())
        .find(|entry| entry.path().unwrap().as_ref() == std::path::Path::new("workspace/input"))
        .expect("exported workspace input");
    let mut contents = String::new();
    entry.read_to_string(&mut contents).unwrap();
    assert_eq!(contents, "changed\n");

    ok(&sandbox(&["start", "agent-one"]));
    assert_eq!(
        ok(&sandbox(&["exec", "agent-one", "--", "cat", "input"])).trim(),
        "changed"
    );
    ok(&sandbox(&["rm", "--force", "agent-one"]));
    ok(&sandbox(&["rm", "--force", "agent-two"]));
    let list = sb.podbag().args(["ps", "-aq"]).output().unwrap();
    assert!(ok(&list).trim().is_empty());
    assert!(!sandbox(&["exec", "agent-one", "true"]).status.success());

    ok(&sb
        .podbag()
        .args([
            "create",
            "--name",
            "ordinary",
            "sandbox-fixture:local",
            "true",
        ])
        .output()
        .unwrap());
    let unrelated = sandbox(&["rm", "--force", "ordinary"]);
    assert!(!unrelated.status.success());
    assert!(stderr(&unrelated).contains("not a Podbag sandbox"));
    ok(&sb.podbag().args(["rm", "ordinary"]).output().unwrap());
}

#[test]
fn git_snapshots_share_the_base_and_export_only_workspace_changes() {
    use std::os::unix::fs::{PermissionsExt, symlink};

    let sb = Sandbox::new();
    let repo = sb.tmp.path().join("repo: with spaces");
    fs::create_dir(&repo).unwrap();
    let git = |args: &[&str]| {
        ok(&Command::new("git")
            .current_dir(&repo)
            .args(args)
            .output()
            .unwrap())
    };
    git(&["init", "-qb", "main"]);
    git(&["config", "user.name", "Benchmark"]);
    git(&["config", "user.email", "benchmark@example.invalid"]);
    fs::write(repo.join("input"), "original\n").unwrap();
    fs::write(repo.join("asset"), [0, 128, 255, 1]).unwrap();
    fs::create_dir(repo.join("directory")).unwrap();
    fs::write(repo.join("directory/old"), "old\n").unwrap();
    fs::write(repo.join(".gitattributes"), "archived export-ignore\n").unwrap();
    fs::write(repo.join("archived"), "tracked even with export-ignore\n").unwrap();
    fs::write(repo.join("tool"), "#!/bin/sh\n:").unwrap();
    fs::set_permissions(repo.join("tool"), fs::Permissions::from_mode(0o755)).unwrap();
    symlink("input", repo.join("link")).unwrap();
    git(&["add", "."]);
    git(&["commit", "-qm", "Create original"]);
    let base = git(&["rev-parse", "HEAD"]).trim().to_owned();
    git(&["tag", "original"]);
    fs::write(repo.join("input"), "new HEAD\n").unwrap();
    git(&["commit", "-qam", "Change HEAD"]);
    fs::write(repo.join("untracked"), "host only\n").unwrap();
    fs::write(repo.join("input"), "dirty\n").unwrap();

    import_image(&sb);
    let sandbox = |args: &[&str]| sb.podbag().arg("sandbox").args(args).output().unwrap();
    git(&["branch", "feature/search"]);
    git(&["branch", "feature/cache"]);
    let nested = repo.join("directory");
    let listed_refs: podbag::sandbox::Branches = serde_json::from_str(&ok(&sandbox(&[
        "branches",
        "--json",
        "--repo",
        nested.to_str().unwrap(),
    ])))
    .unwrap();
    assert_eq!(listed_refs.current.as_deref(), Some("main"));
    assert_eq!(
        listed_refs.choices().collect::<Vec<_>>(),
        ["main", "feature/cache", "feature/search"]
    );
    let create = |name, revision: Option<&str>| {
        let mut args = vec![
            "create",
            "--name",
            name,
            "--image",
            "sandbox-fixture:local",
            "--repo",
            repo.to_str().unwrap(),
        ];
        if let Some(revision) = revision {
            args.extend_from_slice(&["--ref", revision]);
        }
        sandbox(&args)
    };
    let (one, two) = std::thread::scope(|scope| {
        let one = scope.spawn(|| create("git-one", Some("original")));
        let two = scope.spawn(|| create("git-two", Some(&base)));
        (ok(&one.join().unwrap()), ok(&two.join().unwrap()))
    });
    let inspect = |id: &str| {
        let json = ok(&sb.podbag().args(["inspect", id.trim()]).output().unwrap());
        let value: serde_json::Value = serde_json::from_str(&json).unwrap();
        value["image"].as_str().expect("snapshot image").to_owned()
    };
    assert_eq!(inspect(&one), inspect(&two));
    let listed: Vec<podbag::sandbox::Summary> =
        serde_json::from_str(&ok(&sandbox(&["list", "--json"]))).unwrap();
    assert_eq!(
        listed.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(),
        ["git-one", "git-two"]
    );
    assert!(listed.iter().all(
        |s| s.status == podbag::sandbox::Status::Running && s.image == "sandbox-fixture:local"
    ));
    let source = listed[0].git.as_ref().expect("Git source");
    assert_eq!(source.reference, "original");
    assert_eq!(source.commit, base);
    assert_eq!(
        std::path::Path::new(&source.repo),
        repo.canonicalize().unwrap()
    );

    let head = ok(&create("git-head", None));
    assert_ne!(inspect(&one), inspect(&head));
    assert_eq!(
        ok(&sandbox(&["exec", "git-head", "--", "cat", "input"])).trim(),
        "new HEAD"
    );

    ok(&sandbox(&[
        "exec",
        "git-one",
        "--",
        "sh",
        "-ec",
        r#"
        test "$(cat input)" = original
        test -x tool
        test -L link
        test -f archived
        test ! -e untracked
        test ! -e .git
        printf 'updated\n' > input
        chmod -x tool
        printf '\000\377\200' > asset
        rm link
        ln -s tool link
        rm -r directory
        mkdir directory
        printf 'new\n' > directory/new
        printf 'outside\n' > /tmp/not-in-patch
    "#,
    ]));
    assert_eq!(
        ok(&sandbox(&["exec", "git-two", "--", "cat", "input"])).trim(),
        "original"
    );
    assert!(ok(&sandbox(&["patch", "git-two"])).is_empty());
    assert_eq!(fs::read(repo.join("input")).unwrap(), b"dirty\n");
    assert!(git(&["diff", "--cached", "--name-only"]).is_empty());
    ok(&sandbox(&["stop", "git-one"]));
    let listed: Vec<podbag::sandbox::Summary> =
        serde_json::from_str(&ok(&sandbox(&["list", "--json"]))).unwrap();
    assert_eq!(
        listed.iter().find(|s| s.name == "git-one").unwrap().status,
        podbag::sandbox::Status::Stopped
    );
    assert_eq!(
        listed.iter().find(|s| s.name == "git-two").unwrap().status,
        podbag::sandbox::Status::Running
    );
    let exported = sandbox(&["patch", "git-one"]);
    assert!(exported.status.success(), "{}", stderr(&exported));
    let content = String::from_utf8(exported.stdout).unwrap();
    assert!(content.starts_with(&format!("base-commit: {base}\n")));
    assert!(content.contains("GIT binary patch"));
    assert!(content.contains("old mode 100755\nnew mode 100644"));
    assert!(!content.contains("not-in-patch"));

    git(&["checkout", "--quiet", "-f", &base]);
    let patch = sb.tmp.path().join("agent.patch");
    fs::write(&patch, content).unwrap();
    git(&["apply", "--check", patch.to_str().unwrap()]);
    git(&["apply", patch.to_str().unwrap()]);
    assert_eq!(fs::read(repo.join("input")).unwrap(), b"updated\n");
    assert_eq!(fs::read(repo.join("asset")).unwrap(), [0, 255, 128]);
    assert_eq!(
        fs::read_link(repo.join("link")).unwrap().to_str(),
        Some("tool")
    );
    assert!(!repo.join("directory/old").exists());
    assert_eq!(fs::read(repo.join("directory/new")).unwrap(), b"new\n");
    for name in ["git-one", "git-two", "git-head"] {
        ok(&sandbox(&["rm", "--force", name]));
    }
    assert!(
        ok(&sb.podbag().args(["ps", "-aq"]).output().unwrap())
            .trim()
            .is_empty()
    );
}

struct McpClient {
    child: std::process::Child,
    output: std::io::BufReader<std::process::ChildStdout>,
    sequence: u32,
}

impl McpClient {
    fn connect(sb: &Sandbox, args: &[&str]) -> Self {
        use std::process::Stdio;
        let mut child = sb
            .podbag()
            .args(["sandbox", "mcp"])
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let output = std::io::BufReader::new(child.stdout.take().unwrap());
        let mut client = Self {
            child,
            output,
            sequence: 0,
        };
        let hello = client.request(
            "initialize",
            serde_json::json!({
                "protocolVersion":"2025-11-25", "capabilities":{},
                "clientInfo":{"name":"@private/assistant","title":"Private Research Agent","version":"1"}
            }),
        );
        assert_eq!(hello["serverInfo"]["name"], "podbag-sandbox");
        client.send(serde_json::json!({"jsonrpc":"2.0","method":"notifications/initialized"}));
        client
    }

    fn send(&mut self, message: serde_json::Value) {
        use std::io::Write;
        writeln!(self.child.stdin.as_mut().unwrap(), "{message}").unwrap();
    }

    fn request(&mut self, method: &str, params: serde_json::Value) -> serde_json::Value {
        use std::io::BufRead;
        self.sequence += 1;
        self.send(
            serde_json::json!({"jsonrpc":"2.0","id":self.sequence,"method":method,"params":params}),
        );
        loop {
            let mut line = String::new();
            assert!(
                self.output.read_line(&mut line).unwrap() > 0,
                "server closed during {method}"
            );
            let message: serde_json::Value = serde_json::from_str(&line).unwrap();
            if message["id"] == self.sequence {
                assert!(message.get("result").is_some(), "{message}");
                return message["result"].clone();
            }
        }
    }

    fn call(&mut self, name: &str, args: serde_json::Value) -> serde_json::Value {
        self.request(
            "tools/call",
            serde_json::json!({"name":name, "arguments":args}),
        )
    }
}

impl Drop for McpClient {
    fn drop(&mut self) {
        drop(self.child.stdin.take());
        let _ = self.child.wait();
    }
}

#[test]
fn mcp_pins_workspace_access_and_recovers_a_branch_patch() {
    use serde_json::json;
    let sb = Sandbox::new();
    let repo = sb.tmp.path().join("project");
    fs::create_dir(&repo).unwrap();
    for args in [
        vec!["init", "-qb", "main"],
        vec![
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@example.invalid",
            "commit",
            "--allow-empty",
            "-qm",
            "Base",
        ],
    ] {
        ok(&Command::new("git")
            .current_dir(&repo)
            .args(args)
            .output()
            .unwrap());
    }
    let check = |scope: &str, value: &str| {
        sb.podbag()
            .args(["sandbox", "mcp", "--check", scope, value])
            .output()
            .unwrap()
    };
    assert!(ok(&check("--repo", repo.to_str().unwrap())).is_empty());
    assert!(!check("--sandbox", "missing").status.success());
    import_image(&sb);
    let mut project = McpClient::connect(
        &sb,
        &[
            "--repo",
            repo.to_str().unwrap(),
            "--image",
            "sandbox-fixture:local",
        ],
    );
    assert_eq!(
        project.call("sandbox_branches", json!({}))["structuredContent"]["current"],
        "main"
    );
    for name in ["search", "cache"] {
        let created = project.call(
            "sandbox_create",
            json!({"name":name,"reference":"main","model":"private/research:latest"}),
        );
        assert_eq!(created["isError"], false, "{created}");
    }
    assert!(ok(&check("--sandbox", "search")).is_empty());
    let mut selected = McpClient::connect(&sb, &["--sandbox", "search"]);
    let tools = selected.request("tools/list", json!({}));
    assert!(
        !tools["tools"]
            .as_array()
            .unwrap()
            .iter()
            .any(|t| t["name"] == "sandbox_create" || t["name"] == "sandbox_branches")
    );
    let list = selected.call("sandbox_list", json!({}));
    let rows = list["structuredContent"]["sandboxes"].as_array().unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["assigned_agent"], "Private Research Agent");
    assert_eq!(rows[0]["assigned_model"], "private/research:latest");
    let denied = selected.call("sandbox_stop", json!({"sandbox":"cache"}));
    assert_eq!(denied["isError"], true, "{denied}");
    let exec = selected.call("sandbox_exec", json!({"argv":["sh","-c","echo changed > result; echo output; echo diagnostic >&2; exit 7"]}));
    assert_eq!(exec["isError"], true);
    assert_eq!(exec["structuredContent"]["exit_code"], 7);
    assert_eq!(exec["structuredContent"]["stdout"], "output\n");
    assert_eq!(exec["structuredContent"]["stderr"], "diagnostic\n");
    assert_eq!(selected.call("sandbox_stop", json!({}))["isError"], false);
    let patch = selected.call("sandbox_patch", json!({}));
    assert!(
        patch["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("+changed")
    );
    assert!(!repo.join("result").exists());
    assert_eq!(selected.call("sandbox_remove", json!({}))["isError"], false);
    assert_eq!(
        project.call("sandbox_create", json!({"name":"search"}))["isError"],
        false
    );
    assert_eq!(
        selected.call("sandbox_exec", json!({"argv":["true"]}))["isError"],
        true
    );
}
