//! `tubesonar update`: fetches the newest release, checks it, and swaps this program for it.

use crate::yt::{Res, Yt};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{env, fs};

const REPO: &str = "ToxinNozaki/tubesonar-mcp";

fn asset() -> Option<&'static str> {
    Some(match (env::consts::OS, env::consts::ARCH) {
        ("windows", "x86_64") => "tubesonar-windows-x64.exe",
        ("linux", "x86_64") => "tubesonar-linux-x64",
        ("linux", "aarch64") => "tubesonar-linux-arm64",
        ("macos", _) => "tubesonar-macos-universal",
        _ => return None,
    })
}

fn newer(a: &str, b: &str) -> bool {
    let n = |s: &str| -> Vec<u64> {
        s.trim_start_matches('v').split('.').map(|p| p.parse().unwrap_or(0)).collect()
    };
    n(a) > n(b)
}

/// The newest version, when it is newer than this one.
pub fn available(yt: &Yt, ttl: i64) -> Option<String> {
    if env::var("TUBESONAR_UPDATE_CHECK").is_ok_and(|v| v == "off")
        || env::var_os("TUBESONAR_TEST_URL").is_some()
    {
        return None;
    }
    let tag = match yt.store.cached("latest-release", ttl) {
        Some(v) => v,
        None => {
            let (status, body) =
                yt.download(&format!("https://api.github.com/repos/{REPO}/releases/latest")).ok()?;
            let v: Value = serde_json::from_slice(&body).ok().filter(|_| status == 200)?;
            yt.store.put("latest-release", &json!(v["tag_name"]));
            v["tag_name"].clone()
        }
    };
    let tag = tag.as_str()?.to_string();
    newer(&tag, env!("CARGO_PKG_VERSION")).then_some(tag)
}

fn checksum<'a>(sums: &'a str, file: &str) -> Option<&'a str> {
    sums.lines().find_map(|l| {
        let (hash, name) = l.split_once(char::is_whitespace)?;
        (name.trim() == file).then_some(hash)
    })
}

pub fn update() -> Res<()> {
    let yt = Yt::new(crate::store::Store::open());
    let Some(tag) = available(&yt, 0) else {
        println!("TubeSonar {} is the newest version.", env!("CARGO_PKG_VERSION"));
        return Ok(());
    };
    let file =
        asset().ok_or("There is no ready made download for this system. Use cargo install instead.")?;
    let base = format!("https://github.com/{REPO}/releases/download/{tag}");
    println!("Downloading {tag}...");
    let get = |name: &str| match yt.download(&format!("{base}/{name}"))? {
        (200, b) => Ok(b),
        (s, _) => Err(format!("{name} is not available in {tag} yet (HTTP {s})")),
    };
    let (sums, program) = (get("SHA256SUMS")?, get(file)?);
    let have: String = Sha256::digest(&program).iter().map(|b| format!("{b:02x}")).collect();
    if checksum(&String::from_utf8_lossy(&sums), file).is_none_or(|w| !w.eq_ignore_ascii_case(&have)) {
        return Err("The download did not match its checksum. Nothing was changed.".into());
    }
    let exe = env::current_exe().map_err(|e| e.to_string())?;
    let (new, old) = (exe.with_extension("new"), exe.with_extension("old"));
    fs::write(&new, program).map_err(|e| format!("Could not save the update: {e}"))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&new, fs::Permissions::from_mode(0o755)).map_err(|e| e.to_string())?;
    }
    // A running program cannot be overwritten on Windows, but it can be renamed.
    let _ = fs::remove_file(&old);
    fs::rename(&exe, &old).map_err(|e| format!("Could not replace the program: {e}"))?;
    if let Err(e) = fs::rename(&new, &exe) {
        let _ = fs::rename(&old, &exe);
        return Err(format!("Could not replace the program: {e}"));
    }
    let _ = fs::remove_file(&old);
    println!("Updated to {tag}. Restart your AI app to use it.");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_and_checksums() {
        assert!(newer("v0.10.0", "0.9.9"));
        assert!(!newer("v0.2.0", "0.2.0"));
        assert_eq!(checksum("aa  x.exe\nbb  y\n", "y"), Some("bb"));
        assert_eq!(checksum("aa  x.exe\n", "exe"), None);
    }
}
