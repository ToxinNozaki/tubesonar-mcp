//! `tubesonar app`: the same tools with a screen, for use without an assistant. Served to this computer only.

use crate::tools::{self, Block};
use crate::util::base64;
use crate::yt::Yt;
use crate::{owner, secret, store};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::Arc;
use std::time::Duration;

const PAGE: &str = include_str!("app.html");
const LOGO: &str = include_str!("../assets/logo.svg");

struct App {
    yt: Yt,
    host: String,
    token: String,
}

fn run(app: &App, body: &[u8]) -> Value {
    let Ok(v) = serde_json::from_slice::<Value>(body) else {
        return json!({"ok": false, "text": "Bad request"});
    };
    let name = v["tool"].as_str().unwrap_or_default();
    let args = v["args"].as_object().cloned().unwrap_or_default();
    match catch_unwind(AssertUnwindSafe(|| tools::call(&app.yt, name, &args))) {
        Ok(Some(Ok(blocks))) => {
            let (mut text, mut images) = (String::new(), Vec::new());
            for b in blocks {
                match b {
                    Block::Text(t) => text += &format!("{t}\n"),
                    Block::Jpeg(d) => images.push(base64(&d)),
                }
            }
            json!({"ok": true, "text": text, "images": images})
        }
        Ok(Some(Err(e))) => json!({"ok": false, "text": e}),
        Ok(None) => json!({"ok": false, "text": "Unknown tool"}),
        Err(_) => {
            json!({"ok": false, "text": "TubeSonar hit a bug on this one. Please report it on GitHub."})
        }
    }
}

fn answer(app: &App, mut s: TcpStream) -> std::io::Result<()> {
    s.set_read_timeout(Some(Duration::from_secs(10)))?;
    let mut r = BufReader::new(s.try_clone()?);
    let mut first = String::new();
    r.by_ref().take(8192).read_line(&mut first)?;
    let (mut host, mut token, mut length) = (String::new(), String::new(), 0usize);
    loop {
        let mut h = String::new();
        if r.by_ref().take(8192).read_line(&mut h)? < 3 {
            break;
        }
        let Some((k, v)) = h.split_once(':') else { continue };
        match k.to_ascii_lowercase().as_str() {
            "host" => host = v.trim().to_string(),
            "x-tubesonar" => token = v.trim().to_string(),
            "content-length" => length = v.trim().parse().unwrap_or(0),
            _ => {}
        }
    }
    let mut parts = first.split(' ');
    let (method, path) = (parts.next().unwrap_or(""), parts.next().unwrap_or(""));
    // The host check stops other websites from reaching this page through a made up address, and the
    // token stops them from calling it.
    let (status, kind, body) = if host != app.host {
        ("403 Forbidden", "text/plain", "Wrong address".to_string())
    } else {
        match (method, path) {
            ("GET", "/") => (
                "200 OK",
                "text/html; charset=utf-8",
                PAGE.replace("{{token}}", &app.token).replace("{{version}}", env!("CARGO_PKG_VERSION")),
            ),
            ("GET", "/logo.svg") => ("200 OK", "image/svg+xml", LOGO.to_string()),
            ("POST", "/call") if token == app.token && length <= 100_000 => {
                let mut body = vec![0; length];
                r.read_exact(&mut body)?;
                ("200 OK", "application/json", run(app, &body).to_string())
            }
            ("POST", "/call") => ("403 Forbidden", "text/plain", "Reload the page".to_string()),
            _ => ("404 Not Found", "text/plain", "Not found".to_string()),
        }
    };
    write!(
        s,
        "HTTP/1.1 {status}\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nX-Frame-Options: DENY\r\nReferrer-Policy: no-referrer\r\n\
         Content-Security-Policy: default-src 'none'; style-src 'unsafe-inline'; script-src 'unsafe-inline'; img-src 'self' data: https://i.ytimg.com; connect-src 'self'; base-uri 'none'; form-action 'none'\r\n\
         Connection: close\r\n\r\n",
        body.len()
    )?;
    s.write_all(body.as_bytes())
}

pub fn serve(open: bool) -> Result<(), String> {
    // The same address every time, so it can be bookmarked. Any free one when it is taken.
    let l = TcpListener::bind("127.0.0.1:4780")
        .or_else(|_| TcpListener::bind("127.0.0.1:0"))
        .map_err(|e| e.to_string())?;
    let host = l.local_addr().map_err(|e| e.to_string())?.to_string();
    let url = format!("http://{host}/");
    let app = Arc::new(App { yt: Yt::new(store::Store::open()), host, token: secret::random(24) });
    app.yt.store.prune();
    println!("TubeSonar is open at {url}\nKeep this window open while you use it. Close it to stop.");
    if open {
        owner::open_browser(&url);
    }
    for s in l.incoming().flatten() {
        let app = Arc::clone(&app);
        std::thread::spawn(move || {
            let _ = answer(&app, s);
        });
    }
    Ok(())
}
