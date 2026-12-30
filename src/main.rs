mod app;
mod mcp;
mod more;
mod owner;
mod score;
mod secret;
mod setup;
mod store;
mod tools;
mod update;
mod util;
mod yt;

use serde_json::{Map, Value};
use std::io::IsTerminal;
use std::process::ExitCode;

const HELP: &str = "\
TubeSonar, free YouTube research with or without an AI assistant

  tubesonar app                open TubeSonar in your browser
  tubesonar setup              save an API key and add TubeSonar to your MCP clients
  tubesonar key                add or change the API key
  tubesonar login [file]       sign in to your own channel for private stats, read only
  tubesonar logout             sign out and delete the login
  tubesonar update             get the newest version
  tubesonar check              check everything you track, good for a scheduled task
  tubesonar status             quota left today
  tubesonar tools              list the tools
  tubesonar call TOOL k=v ...  run one tool, for example:
                               tubesonar call keywords seed=\"police bodycam\"
  tubesonar backtest           which title patterns go with views, over all videos seen so far
  tubesonar install            only add TubeSonar to your MCP clients
  tubesonar serve              run the MCP server (your client does this for you)
";

/// Turns `days=30 popular=true channels=[\"a\",\"b\"] topic=cats` into tool arguments.
fn parse_args(list: &[String]) -> Result<Map<String, Value>, String> {
    list.iter()
        .map(|a| {
            let (k, v) = a.split_once('=').ok_or(format!("'{a}' should look like name=value"))?;
            let value = match serde_json::from_str::<Value>(v) {
                Ok(j) if !j.is_string() && !j.is_null() => j,
                _ => Value::String(v.to_string()),
            };
            Ok((k.to_string(), value))
        })
        .collect()
}

fn run(name: &str, args: &Map<String, Value>) -> Result<(), String> {
    let yt = yt::Yt::new(store::Store::open());
    let out = tools::call(&yt, name, args).ok_or(format!("No tool called '{name}'"))??;
    for b in out {
        match b {
            tools::Block::Text(t) => println!("{t}"),
            tools::Block::Jpeg(d) => println!("(image, {} KB)", d.len() / 1024),
        }
    }
    Ok(())
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let result = match args.first().map(String::as_str) {
        None if std::io::stdin().is_terminal() => app::serve(true),
        None | Some("serve") => {
            mcp::serve(yt::Yt::new(store::Store::open()));
            Ok(())
        }
        Some("setup") => setup::setup(),
        Some("key") => setup::key(),
        Some("install") => setup::install(),
        Some("app") => app::serve(args.get(1).is_none_or(|a| a != "--no-open")),
        Some("update") => update::update(),
        Some("login") => owner::login(args.get(1)),
        Some("logout") => owner::logout(),
        Some("backtest") => more::backtest(&yt::Yt::new(store::Store::open())).map(|s| println!("{s}")),
        Some("status") => run("status", &Map::new()),
        Some("check") => run("track", &Map::from_iter([("action".to_string(), "check".into())])),
        Some("tools") => {
            for t in tools::definitions(&yt::Yt::new(store::Store::open())).as_array().into_iter().flatten() {
                println!("{}: {}", t["name"].as_str().unwrap_or(""), t["description"].as_str().unwrap_or(""));
            }
            Ok(())
        }
        Some("call") if args.len() > 1 => parse_args(&args[2..]).and_then(|a| run(&args[1], &a)),
        Some("version" | "--version" | "-V") => {
            println!("tubesonar {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        Some("help" | "--help" | "-h") => {
            print!("{HELP}");
            Ok(())
        }
        _ => Err(format!("Unknown command.\n\n{HELP}")),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}
