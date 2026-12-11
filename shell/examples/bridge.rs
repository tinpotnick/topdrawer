//! Development only: serves the interface and the shell's commands to a
//! browser on this machine, so the interface can be worked on without
//! building the app. It hands decrypted data to anything that can reach the
//! port, so it listens on the loopback address only and must never ship.
//!
//!     cargo run -p topdrawer-shell --example bridge -- <data dir> <ui dir> [port]

use serde_json::{json, Value as Json};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};
use topdrawer_shell::{OsEntropy, Shell};

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() < 3 {
        eprintln!("usage: bridge <data dir> <ui dir> [port]");
        std::process::exit(2);
    }
    let ui = PathBuf::from(&args[2]);
    let port = args.get(3).map_or("7878", String::as_str);
    let mut shell = Shell::new(Path::new(&args[1]), OsEntropy);
    let listener = TcpListener::bind(format!("127.0.0.1:{port}")).expect("cannot listen");
    eprintln!("Top Drawer development bridge on http://127.0.0.1:{port}/ (not for real data)");
    for stream in listener.incoming().flatten() {
        let _ = serve(stream, &mut shell, &ui);
    }
}

fn serve(mut stream: TcpStream, shell: &mut Shell<OsEntropy>, ui: &Path) -> std::io::Result<()> {
    let mut reader = BufReader::new(stream.try_clone()?);
    let mut request = String::new();
    reader.read_line(&mut request)?;
    let mut length = 0;
    loop {
        let mut line = String::new();
        reader.read_line(&mut line)?;
        if line.trim().is_empty() {
            break;
        }
        if let Some((name, value)) = line.split_once(':') {
            if name.eq_ignore_ascii_case("content-length") {
                length = value.trim().parse().unwrap_or(0);
            }
        }
    }
    let mut parts = request.split_whitespace();
    let (method, path) = (parts.next().unwrap_or(""), parts.next().unwrap_or("/"));

    if method == "POST" && path == "/call" {
        let mut body = vec![0; length];
        reader.read_exact(&mut body)?;
        let request: Json = serde_json::from_slice(&body).unwrap_or(Json::Null);
        let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64);
        let command = request["command"].as_str().unwrap_or("");
        let reply = match shell.call(command, &request["args"], now) {
            Ok(value) => json!({ "ok": value }),
            Err(message) => json!({ "error": message }),
        };
        return respond(&mut stream, "200 OK", "application/json", reply.to_string().as_bytes());
    }

    let name = match path.split('?').next().unwrap_or("/") {
        "/" => "index.html",
        other => other.trim_start_matches('/'),
    };
    if name.contains("..") {
        return respond(&mut stream, "400 Bad Request", "text/plain", b"no");
    }
    match std::fs::read(ui.join(name)) {
        Ok(bytes) => {
            let kind = match name.rsplit('.').next() {
                Some("html") => "text/html; charset=utf-8",
                Some("js") => "text/javascript; charset=utf-8",
                Some("css") => "text/css; charset=utf-8",
                Some("svg") => "image/svg+xml",
                Some("woff2") => "font/woff2",
                _ => "application/octet-stream",
            };
            respond(&mut stream, "200 OK", kind, &bytes)
        }
        Err(_) => respond(&mut stream, "404 Not Found", "text/plain", b"not found"),
    }
}

fn respond(stream: &mut TcpStream, status: &str, kind: &str, body: &[u8]) -> std::io::Result<()> {
    write!(
        stream,
        "HTTP/1.1 {status}\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
        body.len()
    )?;
    stream.write_all(body)
}
