//! Start an unborn branch with an explicit empty commit from Desktop.
use std::path::Path;
use std::process::{Command, Stdio};

pub fn create(repo: &Path, reference: &str) -> Result<(), String> {
    if !repo.is_absolute() || !reference.starts_with("refs/heads/") {
        return Err("Select a local repository and branch.".into());
    }
    let run = |args: &[&str]| -> Result<String, String> {
        let mut cmd = Command::new("git");
        cmd.arg("-C").arg(repo).args(args).stdin(Stdio::null());
        for key in [
            "GIT_DIR",
            "GIT_COMMON_DIR",
            "GIT_WORK_TREE",
            "GIT_INDEX_FILE",
            "GIT_NAMESPACE",
            "GIT_OBJECT_DIRECTORY",
            "GIT_ALTERNATE_OBJECT_DIRECTORIES",
        ] {
            cmd.env_remove(key);
        }
        let output = cmd.output().map_err(|e| format!("Git: {e}"))?;
        if !output.status.success() {
            return Err(String::from_utf8_lossy(&output.stderr).trim().to_owned());
        }
        String::from_utf8(output.stdout)
            .map(|s| s.trim_end().to_owned())
            .map_err(|e| e.to_string())
    };
    if run(&["symbolic-ref", "HEAD"])? != reference {
        return Err("The current branch changed. Select the branch again.".into());
    }
    let tree = run(&["mktree"])?;
    let commit = run(&["commit-tree", &tree, "-m", "Initial commit"])?;
    // The empty expected object ID only permits creation. A racing commit always wins.
    run(&[
        "update-ref",
        "--no-deref",
        "-m",
        "Initial commit",
        reference,
        &commit,
        "",
    ])?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn initial_commit_preserves_the_index_and_never_replaces_an_existing_ref() {
        let dir = tempfile::tempdir().unwrap();
        let repo = dir.path();
        let git = |args: &[&str]| {
            let out = Command::new("git")
                .arg("-C")
                .arg(repo)
                .args(args)
                .output()
                .unwrap();
            assert!(
                out.status.success(),
                "{}",
                String::from_utf8_lossy(&out.stderr)
            );
            String::from_utf8(out.stdout).unwrap().trim().to_owned()
        };
        git(&["init", "-b", "main"]);
        git(&["config", "user.name", "Test"]);
        git(&["config", "user.email", "test@example.org"]);
        std::fs::write(repo.join("file"), "keep").unwrap();
        git(&["add", "file"]);
        assert!(create(repo, "refs/heads/other").is_err());
        create(repo, "refs/heads/main").unwrap();
        assert_eq!(git(&["ls-tree", "--name-only", "HEAD"]), "");
        assert_eq!(git(&["diff", "--cached", "--name-only"]), "file");
        let id = git(&["rev-parse", "HEAD"]);
        assert!(create(repo, "refs/heads/main").is_err());
        assert_eq!(git(&["rev-parse", "HEAD"]), id);
    }
}
