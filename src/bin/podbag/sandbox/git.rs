use super::WORKSPACE;
use podbag::build::cache;
use podbag::store::layer::{self, Entry, EntryKind};
use podbag::store::object::ObjectStore;
use podbag::store::{Committed, Store, ops::StoreOp, tree};
use podbag::{Container, ContainerHandle, Error, ErrorKind, Image, Result};
use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fs::{self, File};
use std::io::{self, BufRead, BufReader, Read, Seek, Write};
use std::os::unix::ffi::OsStringExt;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use podbag::sandbox::{Branches, COMMIT_LABEL, REF_LABEL, REPO_LABEL};

pub(super) struct Snapshot {
    repo: PathBuf,
    commit: String,
    reference: String,
    tree: String,
}

impl Snapshot {
    pub(super) fn resolve(repo: &Path, revision: &str) -> Result<Self> {
        let repo = repository(repo)?;
        let commit = git_text(git(&repo).args([
            "rev-parse",
            "--verify",
            "--end-of-options",
            &format!("{revision}^{{commit}}"),
        ]))?;
        let tree =
            git_text(git(&repo).args(["rev-parse", "--verify", &format!("{commit}^{{tree}}")]))?;
        Ok(Self {
            repo,
            commit,
            tree,
            reference: revision.to_owned(),
        })
    }

    pub(super) fn image(&self, base: &Image) -> Result<Image> {
        let dirs = podbag::paths::dirs()?;
        let store = Store::open_existing(&dirs)
            .ok_or_else(|| invalid("the base image store is missing"))?;
        let cache_dir = store.build_cache_dir();
        let key = cache::key(&base.digest, "sandbox-git-v1", &[], &self.tree);
        let locks = dirs.runtime.join("sandbox-git");
        fs::create_dir_all(&locks).map_err(io_error)?;
        // Bound the number of locks and let different trees build in parallel.
        let lock = File::options()
            .create(true)
            .truncate(false)
            .write(true)
            .open(locks.join(&key[..2]))
            .map_err(io_error)?;
        lock.lock().map_err(io_error)?;
        if let Some(image) = cache::get(&cache_dir, &key).and_then(|entry| entry.image)
            && store.has_image(&image)
        {
            return Image::get(&image);
        }

        let (_, record) = store.find(&base.digest)?;
        let mut config = record.config;
        // A base image's volume must not hide the workspace or divert its changes.
        let workspace = Path::new(WORKSPACE);
        config.volumes.retain(|value| {
            let path = Path::new(value);
            !path.starts_with(workspace) && !workspace.starts_with(path)
        });
        let mut archive = pack_tree(&self.repo, &self.tree)?;
        let mut diff_ids = record.diff_ids;
        let value = podbag::helper::run_store_op_with_input(
            &StoreOp::CommitLayer {
                base: diff_ids.clone(),
                config: config.clone(),
                created: 0,
            },
            &mut archive,
        )?;
        let committed: Committed = serde_json::from_value(value).map_err(|error| {
            Error::new(
                ErrorKind::Internal,
                "cannot read the stored Git snapshot",
                error.to_string(),
                "report this bug",
            )
        })?;
        diff_ids.push(committed.diff_id);
        cache::put(
            &cache_dir,
            &key,
            &cache::Entry {
                image: Some(committed.image.clone()),
                diff_ids,
                config,
                created: 0,
            },
        );
        Image::get(&committed.image)
    }
}

pub(super) fn branches(repo: &Path) -> Result<Branches> {
    let repo = repository(repo)?;
    // An unborn branch has a symbolic HEAD but no commit for rev-parse to resolve.
    let head = git(&repo)
        .args(["symbolic-ref", "--quiet", "HEAD"])
        .output()
        .map_err(git_io)?;
    let current = match head.status.code() {
        Some(0) => std::str::from_utf8(&head.stdout)
            .map_err(|_| invalid("unexpected branch name"))?
            .trim_end()
            .strip_prefix("refs/heads/")
            .map(str::to_owned),
        Some(1) => None, // detached HEAD
        _ => return Err(invalid(String::from_utf8_lossy(&head.stderr).trim())),
    };
    let names = git_text(git(&repo).args([
        "for-each-ref",
        "--format=%(refname:lstrip=2)",
        "--sort=refname",
        "refs/heads/",
    ]))?;
    Ok(Branches {
        current,
        names: names.lines().map(str::to_owned).collect(),
    })
}

pub(super) fn repository(path: &Path) -> Result<PathBuf> {
    let path = path.canonicalize().map_err(io_error)?;
    let root = path
        .ancestors()
        .find(|dir| dir.join(".git").exists())
        .unwrap_or(&path);
    if root.to_str().is_none() {
        return Err(invalid("the repository path must be UTF-8"));
    }
    Ok(root.to_owned())
}

pub(super) fn label(container: Container, snapshot: Option<&Snapshot>) -> Container {
    // Override inherited labels even for a copied workspace.
    let repo = snapshot
        .map(|s| s.repo.to_string_lossy())
        .unwrap_or_default();
    let commit = snapshot.map(|s| s.commit.as_str()).unwrap_or_default();
    let reference = snapshot.map(|s| s.reference.as_str()).unwrap_or_default();
    container
        .label(REPO_LABEL, repo)
        .label(COMMIT_LABEL, commit)
        .label(REF_LABEL, reference)
}

struct GitEntry<'a> {
    mode: &'a str,
    oid: &'a str,
    path: &'a str,
}

fn entries(list: &[u8]) -> impl Iterator<Item = Result<GitEntry<'_>>> {
    list.split(|byte| *byte == 0)
        .filter(|line| !line.is_empty())
        .map(|line| {
            let parse = || {
                let text = std::str::from_utf8(line).ok()?;
                let (metadata, path) = text.split_once('\t')?;
                let mut fields = metadata.split_whitespace();
                let mode = fields.next()?;
                fields.next()?;
                let oid = fields.next()?;
                Some(GitEntry { mode, oid, path })
            };
            let entry = parse().ok_or_else(|| invalid("invalid or non-UTF-8 Git tree entry"))?;
            if entry
                .path
                .split('/')
                .any(|part| matches!(part, "" | "." | "..") || part.starts_with(".wh."))
                || git_metadata(entry.path)
            {
                return Err(invalid(format!("reserved path {}", entry.path)));
            }
            match entry.mode {
                "040000" | "100644" | "100755" | "120000" => Ok(entry),
                "160000" => Err(invalid(format!("{} is a submodule", entry.path))),
                _ => Err(invalid(format!(
                    "unsupported Git file mode at {}",
                    entry.path
                ))),
            }
        })
}

fn list_tree(repo: &Path, revision: &str) -> Result<Vec<u8>> {
    Ok(git_output(git(repo).args(["ls-tree", "-rzt", "--full-tree", revision]))?.stdout)
}

fn pack_tree(repo: &Path, revision: &str) -> Result<File> {
    let list = list_tree(repo, revision)?;
    let mut file = tempfile::tempfile().map_err(io_error)?;
    let mut tar = tar::Builder::new(&mut file);
    tar.append_data(
        &mut header(tar::EntryType::Directory, 0o755, 0),
        "workspace",
        io::empty(),
    )
    .map_err(io_error)?;
    // Replace any existing /workspace in the base image, including its children.
    tar.append_data(
        &mut header(tar::EntryType::Regular, 0, 0),
        "workspace/.wh..wh..opq",
        io::empty(),
    )
    .map_err(io_error)?;

    let mut batch = git(repo)
        .args(["cat-file", "--batch"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .map_err(git_io)?;
    let mut input = batch.stdin.take().expect("piped Git stdin");
    let mut output = BufReader::new(batch.stdout.take().expect("piped Git stdout"));
    let result = (|| {
        let mut line = String::new();
        for entry in entries(&list) {
            let entry = entry?;
            let path = Path::new("workspace").join(entry.path);
            if entry.mode == "040000" {
                tar.append_data(
                    &mut header(tar::EntryType::Directory, 0o755, 0),
                    path,
                    io::empty(),
                )
                .map_err(io_error)?;
                continue;
            }
            writeln!(input, "{}", entry.oid).map_err(git_io)?;
            line.clear();
            output.read_line(&mut line).map_err(git_io)?;
            let size = line
                .strip_prefix(entry.oid)
                .and_then(|rest| rest.strip_prefix(" blob "))
                .and_then(|size| size.trim_end().parse::<u64>().ok())
                .ok_or_else(|| invalid(format!("cannot read Git blob {}", entry.oid)))?;
            let mut blob = output.by_ref().take(size);
            if entry.mode == "120000" {
                if size > 4095 {
                    return Err(invalid(format!(
                        "symbolic link target is too long at {}",
                        entry.path
                    )));
                }
                let mut link = String::new();
                blob.read_to_string(&mut link).map_err(io_error)?;
                tar.append_link(&mut header(tar::EntryType::Symlink, 0o777, 0), path, link)
                    .map_err(io_error)?;
            } else {
                let mode = if entry.mode == "100755" { 0o755 } else { 0o644 };
                tar.append_data(
                    &mut header(tar::EntryType::Regular, mode, size),
                    path,
                    &mut blob,
                )
                .map_err(io_error)?;
            }
            if blob.limit() != 0 || output.read_until(b'\n', &mut Vec::new()).map_err(git_io)? != 1
            {
                return Err(invalid(format!("incomplete Git blob {}", entry.oid)));
            }
        }
        Ok(())
    })();
    drop(input);
    if result.is_err() {
        let _ = batch.kill();
    }
    let status = batch.wait().map_err(git_io)?;
    result?;
    if !status.success() {
        return Err(invalid(
            "git cat-file exited before the snapshot was complete",
        ));
    }
    tar.into_inner().map_err(io_error)?;
    file.rewind().map_err(io_error)?;
    Ok(file)
}

fn header(kind: tar::EntryType, mode: u32, size: u64) -> tar::Header {
    let mut header = tar::Header::new_gnu();
    header.set_entry_type(kind);
    header.set_mode(mode);
    header.set_uid(0);
    header.set_gid(0);
    // Git stores neither ownership nor times. Stable times share objects across commits.
    header.set_mtime(0);
    header.set_size(size);
    header
}

pub(super) fn write_patch(
    handle: &ContainerHandle,
    labels: &BTreeMap<String, String>,
    out: &mut dyn Write,
) -> Result<()> {
    let (Some(repo), Some(commit)) = (
        labels.get(REPO_LABEL),
        labels.get(COMMIT_LABEL).filter(|s| !s.is_empty()),
    ) else {
        return Err(invalid(
            "patch export requires a sandbox created with --repo",
        ));
    };
    if !matches!(commit.len(), 40 | 64) || !commit.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err(invalid("the stored base commit is invalid"));
    }
    let repo = Path::new(repo);
    let list = list_tree(repo, commit)?;
    let baseline: Vec<_> = entries(&list)
        .map(|item| {
            let item = item?;
            let kind = if item.mode == "040000" {
                EntryKind::Dir
            } else {
                // These keys are Git blobs, not files in the temporary layer store.
                EntryKind::File {
                    object: format!("git:{}", item.oid),
                    size: 0,
                }
            };
            Ok(Entry {
                path: format!("workspace/{}", item.path),
                kind,
                mode: u32::from_str_radix(item.mode, 8).expect("checked Git mode"),
                uid: 0,
                gid: 0,
                xattrs: Vec::new(),
                mtime: None,
            })
        })
        .collect::<Result<_>>()?;
    let scratch = tempfile::tempdir().map_err(io_error)?;
    let objects = ObjectStore::new(scratch.path().join("layer"), false)?;
    let mut archive = handle.layer_under(WORKSPACE)?;
    let mut delta = layer::read_layer(&mut archive, &objects)?;
    io::copy(&mut archive, &mut io::sink()).map_err(io_error)?;
    delta.retain(|e| !git_metadata(&e.path));
    if delta.iter().any(|e| {
        e.path == "workspace"
            && !matches!(
                e.kind,
                EntryKind::Dir | EntryKind::Opaque | EntryKind::Whiteout
            )
    }) {
        return Err(invalid(
            "the workspace root was replaced with a file or symbolic link",
        ));
    }
    let merged = tree::merge(&[baseline.clone(), delta])?;

    let git_objects = scratch.path().join("git-objects");
    fs::create_dir(&git_objects).map_err(io_error)?;
    let alternates = git_output(git(repo).args([
        "rev-parse",
        "--path-format=absolute",
        "--git-path",
        "objects",
    ]))?;
    let alternates = quote_alternate(
        alternates
            .stdout
            .strip_suffix(b"\n")
            .unwrap_or(&alternates.stdout),
    );
    let private_git = || {
        let mut cmd = git(repo);
        cmd.env("GIT_INDEX_FILE", scratch.path().join("index"))
            .env("GIT_OBJECT_DIRECTORY", &git_objects)
            .env("GIT_ALTERNATE_OBJECT_DIRECTORIES", &alternates);
        cmd
    };
    git_output(private_git().args(["read-tree", commit]))?;
    let mut index = tempfile::tempfile().map_err(io_error)?;
    let zero = "0".repeat(commit.len());
    for e in &baseline {
        if matches!(e.kind, EntryKind::File { .. })
            && !merged.entries.get(&e.path).is_some_and(is_git_file)
        {
            write!(index, "0 {zero}\t{}\0", &e.path["workspace/".len()..]).map_err(io_error)?;
        }
    }
    for (path, entry) in merged.entries.range("workspace/".to_string()..) {
        let Some(path) = path.strip_prefix("workspace/") else {
            break;
        };
        let (mode, blob) = match &entry.kind {
            EntryKind::File { object, .. } if object.starts_with("git:") => continue,
            EntryKind::File { object, .. } => {
                let source = objects.path(object);
                fs::set_permissions(&source, fs::Permissions::from_mode(0o600))
                    .map_err(io_error)?;
                let file = File::open(source).map_err(io_error)?;
                (
                    if entry.mode & 0o100 != 0 {
                        "100755"
                    } else {
                        "100644"
                    },
                    file,
                )
            }
            EntryKind::Symlink { target } => {
                let mut file = tempfile::tempfile().map_err(io_error)?;
                file.write_all(target.as_bytes()).map_err(io_error)?;
                file.rewind().map_err(io_error)?;
                ("120000", file)
            }
            _ => continue,
        };
        let oid = git_text(
            private_git()
                .args(["hash-object", "-w", "--stdin", "--no-filters"])
                .stdin(Stdio::from(blob)),
        )?;
        write!(index, "{mode} {oid}\t{path}\0").map_err(io_error)?;
    }
    index.rewind().map_err(io_error)?;
    git_output(
        private_git()
            .args(["update-index", "-z", "--index-info"])
            .stdin(Stdio::from(index)),
    )?;

    let mut patch = tempfile::tempfile().map_err(io_error)?;
    git_output(
        private_git()
            .args([
                "diff",
                "--cached",
                "--binary",
                "--no-color",
                "--no-ext-diff",
                "--no-textconv",
                "--no-renames",
                "--src-prefix=a/",
                "--dst-prefix=b/",
                commit,
                "--",
            ])
            .stdout(Stdio::from(patch.try_clone().map_err(io_error)?)),
    )?;
    if patch.metadata().map_err(io_error)?.len() != 0 {
        writeln!(out, "base-commit: {commit}\n").map_err(io_error)?;
        patch.rewind().map_err(io_error)?;
        io::copy(&mut patch, out).map_err(io_error)?;
    }
    Ok(())
}

fn is_git_file(entry: &Entry) -> bool {
    matches!(
        entry.kind,
        EntryKind::File { .. } | EntryKind::Symlink { .. }
    )
}

fn git_metadata(path: &str) -> bool {
    path.split('/')
        .any(|part| part.eq_ignore_ascii_case(".git"))
}

fn quote_alternate(path: &[u8]) -> OsString {
    let mut quoted = vec![b'"'];
    for byte in path {
        match byte {
            b'\n' => quoted.extend_from_slice(b"\\n"),
            b'\r' => quoted.extend_from_slice(b"\\r"),
            b'"' | b'\\' => quoted.extend_from_slice(&[b'\\', *byte]),
            b => quoted.push(*b),
        }
    }
    quoted.push(b'"');
    OsString::from_vec(quoted)
}

fn git(repo: &Path) -> Command {
    let mut cmd = Command::new("git");
    cmd.arg("--no-pager")
        .args(["-c", "core.fsmonitor=false", "-c"])
        .arg(format!("safe.directory={}", repo.display()))
        .arg("-C")
        .arg(repo)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_OPTIONAL_LOCKS", "0")
        .env("GIT_NO_REPLACE_OBJECTS", "1")
        .env("GIT_NO_LAZY_FETCH", "1");
    for var in [
        "GIT_DIR",
        "GIT_COMMON_DIR",
        "GIT_WORK_TREE",
        "GIT_INDEX_FILE",
        "GIT_OBJECT_DIRECTORY",
        "GIT_ALTERNATE_OBJECT_DIRECTORIES",
        "GIT_NAMESPACE",
    ] {
        cmd.env_remove(var);
    }
    cmd
}

fn git_output(cmd: &mut Command) -> Result<std::process::Output> {
    let output = cmd.output().map_err(git_io)?;
    if output.status.success() {
        return Ok(output);
    }
    Err(Error::new(
        ErrorKind::InvalidInput,
        "Git could not read or write the sandbox snapshot",
        String::from_utf8_lossy(&output.stderr).trim(),
        "check the local repository and revision",
    ))
}

fn git_text(cmd: &mut Command) -> Result<String> {
    String::from_utf8(git_output(cmd)?.stdout)
        .map(|s| s.trim_end().to_string())
        .map_err(|_| invalid("unexpected output from Git"))
}

fn invalid(reason: impl Into<String>) -> Error {
    Error::new(
        ErrorKind::InvalidInput,
        "cannot use the Git sandbox",
        reason,
        "check the repository and sandbox",
    )
}

fn io_error(error: io::Error) -> Error {
    Error::io(
        "cannot read or write the Git sandbox data",
        &error,
        "check permissions and available space",
    )
}

fn git_io(error: io::Error) -> Error {
    Error::io(
        "cannot run Git for the sandbox",
        &error,
        "install Git where the Podbag engine runs",
    )
}
