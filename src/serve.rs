//! A tiny static server: the player is embedded in the binary, the film JSON
//! is read once and served from memory.

use std::path::Path;

use anyhow::Context;

const INDEX: &str = include_str!("../player/index.html");
const STYLE: &str = include_str!("../player/style.css");
const MAIN: &str = include_str!("../player/main.js");
const SCALE: &str = include_str!("../player/scale.js");
const MATRIX: &str = include_str!("../player/matrix.js");
const GRAPH: &str = include_str!("../player/graph.js");

pub fn serve(path: &Path, port: u16) -> anyhow::Result<()> {
    let film = std::fs::read(path).with_context(|| format!("reading {}", path.display()))?;
    let server = tiny_http::Server::http(("127.0.0.1", port))
        .map_err(|e| anyhow::anyhow!("cannot listen on 127.0.0.1:{port}: {e}"))?;
    println!("film: http://127.0.0.1:{port}");
    for request in server.incoming_requests() {
        let url = request.url().split('?').next().unwrap_or("/");
        let (body, content_type, status): (Vec<u8>, &str, u16) = match url {
            "/" | "/index.html" => (INDEX.as_bytes().to_vec(), "text/html; charset=utf-8", 200),
            "/style.css" => (STYLE.as_bytes().to_vec(), "text/css; charset=utf-8", 200),
            "/main.js" => (
                MAIN.as_bytes().to_vec(),
                "text/javascript; charset=utf-8",
                200,
            ),
            "/scale.js" => (
                SCALE.as_bytes().to_vec(),
                "text/javascript; charset=utf-8",
                200,
            ),
            "/matrix.js" => (
                MATRIX.as_bytes().to_vec(),
                "text/javascript; charset=utf-8",
                200,
            ),
            "/graph.js" => (
                GRAPH.as_bytes().to_vec(),
                "text/javascript; charset=utf-8",
                200,
            ),
            "/film.json" => (film.clone(), "application/json", 200),
            _ => (b"not found".to_vec(), "text/plain; charset=utf-8", 404),
        };
        let mut response = tiny_http::Response::from_data(body).with_status_code(status);
        if let Ok(header) = tiny_http::Header::from_bytes("Content-Type", content_type) {
            response = response.with_header(header);
        }
        if let Ok(header) = tiny_http::Header::from_bytes("Cache-Control", "no-store") {
            response = response.with_header(header);
        }
        let _ = request.respond(response);
    }
    Ok(())
}
