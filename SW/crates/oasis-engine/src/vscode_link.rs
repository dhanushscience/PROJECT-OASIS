//! Talks to the OASIS extension in VS Code (`SW/extensions/oasis-vscode`), which runs editor commands
//! by their id. Each VS Code window writes `vscode/<pid>-….json` under the OASIS data folder: the port it
//! listens on (this computer only), a random token, and when it was last in front. Only programs of this
//! user can read the token, and the extension answers nobody without it.

use std::io::{BufRead, BufReader, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpStream};
use std::time::Duration;

use oasis_core::voice::command::vscode::live::Command;
use oasis_platform::paths::OasisPaths;
use serde_json::{json, Value};

/// A window that is there answers at once; a file left by a crash must not hold up a phrase.
const CONNECT: Duration = Duration::from_millis(150);
/// The extension waits at most 1.5 s for each command.
const ANSWER: Duration = Duration::from_secs(15);
const NOT_THERE: &str = "VS Code is not connected: install the OASIS extension (SW/extensions/oasis-vscode)";

/// The windows' ports and tokens, the one last in front first.
fn windows(paths: &OasisPaths) -> Vec<(u16, String)> {
    let Ok(files) = std::fs::read_dir(paths.app_data_root.join("vscode")) else { return Vec::new() };
    let mut found: Vec<(u64, u16, String)> = files
        .flatten()
        .filter(|f| f.path().extension().is_some_and(|e| e == "json"))
        .filter_map(|f| {
            let v: Value = serde_json::from_str(&std::fs::read_to_string(f.path()).ok()?).ok()?;
            Some((v["focusedAt"].as_u64().unwrap_or(0), u16::try_from(v["port"].as_u64()?).ok()?, v["token"].as_str()?.to_string()))
        })
        .collect();
    found.sort_by_key(|(at, ..)| std::cmp::Reverse(*at));
    found.into_iter().map(|(_, port, token)| (port, token)).collect()
}

fn connect(paths: &OasisPaths) -> Option<(TcpStream, String)> {
    windows(paths).into_iter().find_map(|(port, token)| {
        let at = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
        TcpStream::connect_timeout(&at, CONNECT).ok().map(|s| (s, token))
    })
}

/// Whether a VS Code window with the extension is open.
pub fn connected(paths: &OasisPaths) -> bool {
    connect(paths).is_some()
}

/// Run `steps` (a JSON list of `{id, args}`) in the window last in front; `Err` says what went wrong.
pub fn run(paths: &OasisPaths, steps: &str) -> Result<(), String> {
    let steps: Value = serde_json::from_str(steps).map_err(|e| format!("the command could not be read ({e})"))?;
    ask(paths, json!({ "steps": steps })).map(|_| ())
}

/// Every command that window has now, its extensions' included. `Err` also from an extension older than
/// 0.2.0, which cannot list them.
pub fn list(paths: &OasisPaths) -> Result<Vec<Command>, String> {
    let answer = ask(paths, json!({ "list": true }))?;
    let commands = answer["commands"].as_array().ok_or("VS Code sent no commands")?;
    Ok(commands.iter().filter_map(|c| Some(Command { id: c[0].as_str()?.to_string(), title: c[1].as_str().unwrap_or("").to_string() })).collect())
}

fn ask(paths: &OasisPaths, mut request: Value) -> Result<Value, String> {
    let (mut stream, token) = connect(paths).ok_or(NOT_THERE)?;
    request["token"] = json!(token);
    let failed = |e: std::io::Error| format!("VS Code did not answer ({e})");
    stream.set_read_timeout(Some(ANSWER)).map_err(failed)?;
    writeln!(stream, "{}", request).map_err(failed)?;
    let mut line = String::new();
    BufReader::new(stream).read_line(&mut line).map_err(failed)?;
    let answer: Value = serde_json::from_str(&line).map_err(|_| "VS Code did not answer".to_string())?;
    if answer["ok"] == true { Ok(answer) } else { Err(answer["error"].as_str().unwrap_or("VS Code could not do that").to_string()) }
}
