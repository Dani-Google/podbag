//! What a kind node needs so that podbag, not containerd, runs its pods: the podbag
//! program, a systemd unit for `podbag cri serve`, a kubelet drop-in that starts it, and an
//! empty unit file over `containerd.service` (an empty unit is a masked one). The node
//! mounts them read-only from one folder; the stock `kindest/node` image needs no change.

/// The CRI socket of `podbag cri serve` in a node.
pub const SOCKET: &str = "unix:///run/podbag/cri.sock";

/// The folder the macOS VM guest writes for its kind nodes.
pub const VM_DIR: &str = "/run/podbag/kind-node";

/// The unit that runs podbag as the node's container runtime.
pub const UNIT: &str = "\
[Unit]
Description=podbag as the node's container runtime (CRI)
After=local-fs.target network-online.target
Before=kubelet.service

[Service]
ExecStart=/usr/local/bin/podbag cri serve --socket /run/podbag/cri.sock --cni-conf-dir /etc/cni/net.d --cni-bin-dir /opt/cni/bin --cgroup-driver cgroupfs
Restart=always
RestartSec=1
KillMode=process
Delegate=yes
LimitNOFILE=1048576
";

/// The kubelet starts after podbag. The kubelet unit is enabled in the node image, so this
/// starts podbag too, with no symlink.
pub const KUBELET_DROP_IN: &str = "[Unit]\nWants=podbag-cri.service\nAfter=podbag-cri.service\n";

/// Each file of the folder and the path where the node sees it.
pub const FILES: [(&str, &str); 4] = [
    ("podbag", "/usr/local/bin/podbag"),
    (
        "podbag-cri.service",
        "/etc/systemd/system/podbag-cri.service",
    ),
    (
        "20-podbag.conf",
        "/etc/systemd/system/kubelet.service.d/20-podbag.conf",
    ),
    (
        "containerd.service",
        "/etc/systemd/system/containerd.service",
    ),
];

/// The node's mount entries for the files in `dir`, in the form of a kind node's
/// `extraMounts` list items. The host path is quoted: any folder name stays one value.
pub fn mounts(dir: &str) -> String {
    let dir = dir.trim_end_matches('/');
    FILES
        .iter()
        .map(|(name, target)| {
            let source = serde_json::to_string(&format!("{dir}/{name}")).unwrap_or_default();
            format!("  - hostPath: {source}\n    containerPath: {target}\n    readOnly: true\n")
        })
        .collect()
}

/// Write the folder: `program` copied as `podbag`, the unit, the drop-in and the empty
/// `containerd.service`. Each file is replaced whole, so a node never sees half of one.
#[cfg(unix)]
pub fn write(dir: &std::path::Path, program: &std::path::Path) -> Result<(), String> {
    use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
    use std::path::Path;
    let fail = |what: &str, e: std::io::Error| format!("Could not write {what}: {e}");
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o755)
        .create(dir)
        .map_err(|e| fail(&dir.display().to_string(), e))?;
    let place = |name: &str, mode: u32, fill: &dyn Fn(&Path) -> std::io::Result<()>| {
        let temp = dir.join(format!(".{name}.new"));
        fill(&temp)
            .and_then(|()| std::fs::set_permissions(&temp, std::fs::Permissions::from_mode(mode)))
            .and_then(|()| std::fs::rename(&temp, dir.join(name)))
            .map_err(|e| {
                let _ = std::fs::remove_file(&temp);
                fail(&dir.join(name).display().to_string(), e)
            })
    };
    place("podbag", 0o755, &|to| {
        std::fs::copy(program, to).map(|_| ())
    })?;
    place("podbag-cri.service", 0o644, &|to| std::fs::write(to, UNIT))?;
    place("20-podbag.conf", 0o644, &|to| {
        std::fs::write(to, KUBELET_DROP_IN)
    })?;
    place("containerd.service", 0o644, &|to| std::fs::write(to, ""))
}

/// Refuse a program the nodes cannot run: the node image has its own C library, so the
/// program must be a static Linux program for this CPU.
#[cfg(unix)]
pub fn static_program(program: &std::path::Path) -> Result<(), String> {
    use std::os::unix::fs::FileExt;
    let refuse = |why: &str| {
        format!(
            "The Podbag pod runtime needs a static podbag program for the nodes, and {} {why}. Set PODBAG_BIN to the podbag CLI of the release files (podbag-{}-linux)",
            program.display(),
            std::env::consts::ARCH
        )
    };
    let file =
        std::fs::File::open(program).map_err(|e| refuse(&format!("cannot be read ({e})")))?;
    let info = crate::elf::read_elf(&|offset, len| {
        let mut bytes = vec![0; len];
        let read = file.read_at(&mut bytes, offset).ok().filter(|&n| n > 0)?;
        bytes.truncate(read);
        Some(bytes)
    })
    .ok_or_else(|| refuse("is not a Linux program"))?;
    if info.bits != 64 || !crate::elf::Machine::host().runs(info.machine) {
        let bits = info.bits;
        return Err(refuse(&format!(
            "is for {} ({bits}-bit)",
            info.machine.name()
        )));
    }
    match info.interp {
        None => Ok(()),
        Some(interp) => Err(refuse(&format!("needs {interp}"))),
    }
}

/// Refuse a folder whose file system does not let programs run (`noexec`): a bind mount
/// keeps that flag, so the nodes could not start podbag from it.
#[cfg(target_os = "linux")]
pub fn executable_in(dir: &std::path::Path) -> Result<(), String> {
    use std::os::unix::ffi::OsStrExt;
    let path = std::ffi::CString::new(dir.as_os_str().as_bytes()).map_err(|e| e.to_string())?;
    // SAFETY: an all-zero statvfs is a valid buffer, and the path is NUL-terminated.
    let mut fs: libc::statvfs = unsafe { std::mem::zeroed() };
    if unsafe { libc::statvfs(path.as_ptr(), &mut fs) } != 0 {
        let e = std::io::Error::last_os_error();
        return Err(format!("Could not check {}: {e}", dir.display()));
    }
    if fs.f_flag & libc::ST_NOEXEC != 0 {
        return Err(format!(
            "{} is on a file system mounted noexec, so the nodes cannot run podbag from it. Set PODBAG_UI_DIR to a folder on another file system",
            dir.display()
        ));
    }
    Ok(())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A fake program for this CPU, with or without a dynamic loader.
    pub(crate) fn program(interp: Option<&str>) -> Vec<u8> {
        let machine = if cfg!(target_arch = "x86_64") {
            62
        } else {
            183
        };
        crate::elf::elf64(machine, interp, &[])
    }

    #[cfg(unix)]
    #[test]
    fn only_static_programs_for_this_cpu_go_into_the_nodes() {
        let temp = tempfile::tempdir().unwrap();
        let file = |name: &str, bytes: &[u8]| {
            let path = temp.path().join(name);
            std::fs::write(&path, bytes).unwrap();
            path
        };
        static_program(&file("static", &program(None))).unwrap();
        let err = static_program(&file(
            "dynamic",
            &program(Some("/lib64/ld-linux-x86-64.so.2")),
        ))
        .unwrap_err();
        assert!(
            err.contains("static") && err.contains("PODBAG_BIN"),
            "{err}"
        );
        assert!(err.contains("needs /lib64/ld-linux-x86-64.so.2"), "{err}");
        let other = if cfg!(target_arch = "x86_64") {
            183
        } else {
            62
        };
        let err = static_program(&file("other", &crate::elf::elf64(other, None, &[]))).unwrap_err();
        assert!(err.contains("is for"), "{err}");
        let mut bits32 = program(None);
        bits32[4] = 1;
        let err = static_program(&file("32-bit", &bits32)).unwrap_err();
        assert!(
            err.contains("32-bit") || err.contains("not a Linux program"),
            "{err}"
        );
        let err = static_program(&file("text", b"#!/bin/sh\n")).unwrap_err();
        assert!(err.contains("not a Linux program"), "{err}");
        assert!(static_program(&temp.path().join("missing")).is_err());
    }

    #[test]
    fn mounts_name_each_file_read_only() {
        let text = mounts("/srv/kind node/");
        for (name, target) in FILES {
            assert!(
                text.contains(&format!(
                    "  - hostPath: \"/srv/kind node/{name}\"\n    containerPath: {target}\n    readOnly: true\n"
                )),
                "{text}"
            );
        }
        assert_eq!(text.lines().count(), 12);
    }

    #[test]
    fn the_unit_runs_the_cri_server_on_the_socket() {
        assert!(UNIT.contains(&format!(
            "--socket {}",
            SOCKET.trim_start_matches("unix://")
        )));
        assert!(UNIT.contains("--cgroup-driver cgroupfs"));
        assert!(KUBELET_DROP_IN.contains("Wants=podbag-cri.service"));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn noexec_folders_are_refused() {
        executable_in(&std::env::temp_dir()).unwrap();
        let err = executable_in(std::path::Path::new("/proc")).unwrap_err();
        assert!(err.contains("noexec"), "{err}");
    }

    #[cfg(unix)]
    #[test]
    fn write_puts_every_file_in_place_and_replaces_them() {
        use std::os::unix::fs::PermissionsExt;
        let temp = tempfile::tempdir().unwrap();
        let program = temp.path().join("program");
        std::fs::write(&program, b"first").unwrap();
        let dir = temp.path().join("node");
        write(&dir, &program).unwrap();
        let mode = |name: &str| {
            std::fs::metadata(dir.join(name))
                .unwrap()
                .permissions()
                .mode()
                & 0o777
        };
        assert_eq!(std::fs::read(dir.join("podbag")).unwrap(), b"first");
        assert_eq!(mode("podbag"), 0o755);
        assert_eq!(
            std::fs::read_to_string(dir.join("podbag-cri.service")).unwrap(),
            UNIT
        );
        assert_eq!(
            std::fs::read_to_string(dir.join("20-podbag.conf")).unwrap(),
            KUBELET_DROP_IN
        );
        assert_eq!(std::fs::read(dir.join("containerd.service")).unwrap(), b"");
        assert_eq!(mode("containerd.service"), 0o644);
        assert_eq!(mode("."), 0o755);
        std::fs::write(&program, b"second").unwrap();
        write(&dir, &program).unwrap();
        assert_eq!(std::fs::read(dir.join("podbag")).unwrap(), b"second");
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 4);
    }
}
