//! `tubesonar setup`: saves the API key and adds TubeSonar to the MCP clients on this computer.

use crate::store::{home, write_atomic, Store};
use crate::yt::Yt;
use serde_json::{json, Value};
use std::io::{self, IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::{env, fs};

const STEPS: &str = "\
TubeSonar works without a key for keyword ideas, channels and outliers across channels.
A free YouTube API key adds search, comments, tags and subscriber counts. No card needed.

  1. Open https://console.cloud.google.com/projectcreate and create a project
  2. Open https://console.cloud.google.com/apis/library/youtube.googleapis.com and click Enable
  3. Open https://console.cloud.google.com/apis/credentials, click Create credentials, then API key
  4. Restrict it to YouTube Data API v3, then copy it
";

pub fn key() -> Result<(), String> {
    let store = Store::open();
    println!("{STEPS}");
    print!("Paste the key and press Enter (or just Enter to skip): ");
    let _ = io::stdout().flush();
    let mut line = String::new();
    io::stdin().read_line(&mut line).map_err(|e| e.to_string())?;
    let key = line.trim().to_string();
    if key.is_empty() {
        println!("Skipped. Run `tubesonar key` any time to add one.");
        return Ok(());
    }
    let mut yt = Yt::new(store);
    yt.key = Some(key.clone());
    yt.check_key().map_err(|e| format!("YouTube did not accept that key: {e}"))?;
    yt.store.save_secret("key", &key).map_err(|e| format!("Could not save the key: {e}"))?;
    println!("Key works and is saved on this computer only.");
    Ok(())
}

/// Adds this program to a JSON config, keeping everything else in it. Returns false if already there.
pub fn add_to_config(path: &Path, exe: &str) -> Result<bool, String> {
    let old = fs::read_to_string(path).unwrap_or_default();
    let body = old.trim_start_matches('\u{feff}').trim();
    let mut v: Value = if body.is_empty() {
        json!({})
    } else {
        serde_json::from_str(body)
            .map_err(|e| format!("{} is not valid JSON ({e}), left as is", path.display()))?
    };
    let root = v.as_object_mut().ok_or("unexpected config format, left as is")?;
    let servers = root
        .entry("mcpServers")
        .or_insert_with(|| json!({}))
        .as_object_mut()
        .ok_or("unexpected mcpServers format, left as is")?;
    let entry = json!({"command": exe, "args": ["serve"]});
    if servers.get("tubesonar") == Some(&entry) {
        return Ok(false);
    }
    servers.insert("tubesonar".into(), entry);
    if !old.is_empty() {
        let backup = path.with_extension("json.before-tubesonar");
        if !backup.exists() {
            fs::write(&backup, &old).map_err(|e| format!("could not back up the config: {e}"))?;
        }
    }
    let text = serde_json::to_string_pretty(&v).map_err(|e| e.to_string())?;
    write_atomic(path, &text).map_err(|e| format!("could not write {}: {e}", path.display()))?;
    Ok(true)
}

fn desktop_configs() -> Vec<PathBuf> {
    let file = "claude_desktop_config.json";
    let mut dirs = Vec::new();
    if cfg!(windows) {
        if let Some(d) = env::var_os("APPDATA") {
            dirs.push(PathBuf::from(d).join("Claude"));
        }
        // The Store version of Claude keeps its own copy of the folder.
        if let Some(d) = env::var_os("LOCALAPPDATA") {
            for p in fs::read_dir(PathBuf::from(d).join("Packages")).into_iter().flatten().flatten() {
                if p.file_name().to_string_lossy().starts_with("Claude_") {
                    dirs.push(p.path().join("LocalCache").join("Roaming").join("Claude"));
                }
            }
        }
    } else if let Some(h) = home() {
        dirs.push(h.join(if cfg!(target_os = "macos") {
            "Library/Application Support/Claude"
        } else {
            ".config/Claude"
        }));
    }
    dirs.into_iter().filter(|d| d.is_dir()).map(|d| d.join(file)).collect()
}

fn claude_code(exe: &str) -> Option<Result<(), String>> {
    let run = |args: &[&str]| {
        let mut c = if cfg!(windows) {
            let mut c = Command::new("cmd");
            c.args(["/c", "claude"]);
            c
        } else {
            Command::new("claude")
        };
        c.args(args).stdin(Stdio::null()).output().ok()
    };
    run(&["--version"]).filter(|o| o.status.success())?;
    // Adding twice is an error, so an older entry goes first.
    run(&["mcp", "remove", "--scope", "user", "tubesonar"]);
    let o = run(&["mcp", "add", "--scope", "user", "tubesonar", "--", exe, "serve"])?;
    Some(if o.status.success() { Ok(()) } else { Err(String::from_utf8_lossy(&o.stderr).trim().to_string()) })
}

pub fn install() -> Result<(), String> {
    let exe = env::current_exe().map_err(|e| e.to_string())?;
    let exe = exe.to_string_lossy().trim_start_matches(r"\\?\").to_string();
    let mut found = false;
    let mut report = |name: &str, r: Result<bool, String>| {
        found = true;
        match r {
            Ok(true) => println!("{name}: added. Restart it to load TubeSonar."),
            Ok(false) => println!("{name}: already set up"),
            Err(e) => println!("{name}: {e}"),
        }
    };
    for c in desktop_configs() {
        report("Claude Desktop", add_to_config(&c, &exe));
    }
    if let Some(r) = claude_code(&exe) {
        report("Claude Code", r.map(|()| true));
    }
    if let Some(dir) = home().map(|h| h.join(".cursor")).filter(|d| d.is_dir()) {
        report("Cursor", add_to_config(&dir.join("mcp.json"), &exe));
    }
    if !found {
        println!("No MCP client found. Add this to your client's config:");
    } else {
        println!("\nFor any other MCP client:");
    }
    println!("{}", json!({"mcpServers": {"tubesonar": {"command": exe, "args": ["serve"]}}}));
    Ok(())
}

pub fn setup() -> Result<(), String> {
    if Store::open().key().is_some() {
        println!("API key: already saved. Run `tubesonar key` to change it.\n");
    } else if io::stdin().is_terminal() {
        if let Err(e) = key() {
            println!("{e}\nContinuing without a key. Run `tubesonar key` to try again.");
        }
        println!();
    } else {
        println!("No API key yet. Run `tubesonar key` in a terminal to add one.\n");
    }
    install()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn config_keeps_other_servers() {
        let dir = crate::store::temp_store("config").dir;
        fs::create_dir_all(&dir).unwrap();
        let p = dir.join("c.json");
        fs::write(&p, "\u{feff}{\"theme\":\"dark\",\"mcpServers\":{\"other\":{\"command\":\"x\"}}}").unwrap();
        assert_eq!(add_to_config(&p, "/bin/t"), Ok(true));
        assert_eq!(add_to_config(&p, "/bin/t"), Ok(false));
        let v: Value = serde_json::from_str(&fs::read_to_string(&p).unwrap()).unwrap();
        assert_eq!(v["theme"], "dark");
        assert_eq!(v["mcpServers"]["other"]["command"], "x");
        assert_eq!(v["mcpServers"]["tubesonar"]["command"], "/bin/t");
        fs::write(&p, "{broken").unwrap();
        assert!(add_to_config(&p, "/bin/t").is_err());
        assert_eq!(fs::read_to_string(&p).unwrap(), "{broken");
    }
}
