use std::ffi::{CStr, OsStr};
use std::os::unix::ffi::OsStrExt;
use std::path::Path;
use std::process::Command;

/// Keychain Services resolves the login keychain through HOME. A separate
/// Podbag or Docker configuration can still use the signed-in account's keychain.
pub(crate) fn use_account_home(command: &mut Command) {
    if Path::new(command.get_program()).file_name()
        != Some(OsStr::new("docker-credential-osxkeychain"))
    {
        return;
    }

    let mut buffer = [0; 16_384];
    let mut account = std::mem::MaybeUninit::<libc::passwd>::uninit();
    let mut result = std::ptr::null_mut();
    // SAFETY: getpwuid_r writes the record and strings into storage owned here.
    // A successful, non-null result keeps the string valid until we set the environment.
    unsafe {
        if libc::getpwuid_r(
            libc::geteuid(),
            account.as_mut_ptr(),
            buffer.as_mut_ptr(),
            buffer.len(),
            &mut result,
        ) == 0
            && !result.is_null()
            && !(*result).pw_dir.is_null()
        {
            let home = OsStr::from_bytes(CStr::from_ptr((*result).pw_dir).to_bytes());
            if Path::new(home).is_absolute() {
                command.env("HOME", home);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_macos_keychain_helper_uses_the_account_home() {
        let isolated = "/private/tmp/podbag-isolated-home";
        for helper in ["docker-credential-osxkeychain", "docker-credential-other"] {
            let mut command = Command::new(helper);
            command.env("HOME", isolated).env("DOCKER_CONFIG", isolated);
            use_account_home(&mut command);
            let env: std::collections::BTreeMap<_, _> = command.get_envs().collect();
            let home = env[OsStr::new("HOME")].unwrap();
            assert_eq!(env[OsStr::new("DOCKER_CONFIG")], Some(OsStr::new(isolated)));
            assert_eq!(
                home == OsStr::new(isolated),
                helper != "docker-credential-osxkeychain"
            );
            assert!(Path::new(home).is_absolute());
        }
    }
}
