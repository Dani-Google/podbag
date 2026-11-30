#![cfg(target_os = "linux")]
mod common;
use common::*;

#[test]
fn renamed_cli_can_import_without_a_helper_in_path() {
    // Run as root so this tests helper discovery without needing an AppArmor profile
    // for each copied filename. The archive needs no rootfs or external registry.
    if !root_mode() {
        return;
    }
    for (name, override_bin) in [("podbag-x86_64-linux", None), ("custom-engine", Some(""))] {
        let mut sb = Sandbox::with_env("PATH", "/nonexistent");
        if let Some(bin) = override_bin {
            sb.env.push(("PODBAG_BIN".into(), bin.into()));
        }
        let archive = sb.tmp.path().join("rootfs.tar");
        tar::Builder::new(std::fs::File::create(&archive).unwrap())
            .finish()
            .unwrap();
        let copy = sb.tmp.path().join(name);
        std::fs::copy(BIN, &copy).unwrap();
        let out = sb
            .podbag_bin(copy.to_str().unwrap())
            .env_remove("PODBAG_BIN")
            .args(["image", "import"])
            .arg(&archive)
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(0), "{name}: {}", stderr(&out));
        assert!(stdout(&out).starts_with("sha256:"), "{out:?}");

        sb.env
            .push(("PODBAG_BIN".into(), "/nonexistent/explicit-helper".into()));
        let out = sb
            .podbag_bin(copy.to_str().unwrap())
            .args(["image", "import"])
            .arg(&archive)
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(125));
        assert!(stderr(&out).contains("PODBAG_BIN is set to /nonexistent/explicit-helper"));
    }
}
