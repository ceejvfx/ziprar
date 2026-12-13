use std::io::Read;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

pub struct LanServer {
    stop: Arc<AtomicBool>,
    pub url: String,
}

fn local_ip() -> Option<String> {
    // UDP connect trick to find the LAN interface address.
    let sock = std::net::UdpSocket::bind("0.0.0.0:0").ok()?;
    sock.connect("8.8.8.8:80").ok()?;
    Some(sock.local_addr().ok()?.ip().to_string())
}

fn qr_svg(text: &str) -> String {
    match qrcode::QrCode::new(text.as_bytes()) {
        Ok(code) => code
            .render::<qrcode::render::svg::Color>()
            .min_dimensions(240, 240)
            .build(),
        Err(_) => String::new(),
    }
}

#[tauri::command]
pub fn send_to_phone_start(
    state: tauri::State<crate::state::AppState>,
    paths: Vec<String>,
) -> Result<serde_json::Value, String> {
    let mut guard = state.lan.lock().unwrap();
    if let Some(s) = guard.as_ref() {
        return Ok(serde_json::json!({"url": s.url, "qrSvg": qr_svg(&s.url)}));
    }
    let files: Vec<PathBuf> = paths.iter().map(PathBuf::from).collect();
    let server = tiny_http::Server::http("0.0.0.0:0").map_err(|e| e.to_string())?;
    let port = server.server_addr().to_ip().map(|a| a.port()).unwrap_or(0);
    let ip = local_ip().unwrap_or_else(|| "127.0.0.1".into());
    let url = format!("http://{}:{}/", ip, port);
    let stop = Arc::new(AtomicBool::new(false));
    let stop2 = stop.clone();
    std::thread::spawn(move || {
        for req in server.incoming_requests() {
            if stop2.load(Ordering::Relaxed) {
                break;
            }
            let url_path = req.url().to_string();
            if url_path == "/" {
                let mut links = String::new();
                for (i, f) in files.iter().enumerate() {
                    let name = f
                        .file_name()
                        .map(|n| n.to_string_lossy().to_string())
                        .unwrap_or_default();
                    links.push_str(&format!(
                        "<li><a href=\"/f/{}\">{}</a></li>",
                        i,
                        html_escape(&name)
                    ));
                }
                let page = format!(
                    "<!doctype html><html><head><meta name=\"viewport\" content=\"width=device-width,initial-scale=1\"><title>ZipRAR by CJVFX</title></head><body style=\"font-family:system-ui,sans-serif;padding:24px\"><h2>ZipRAR by CJVFX</h2><p>Tap a file to download it to this phone.</p><ul>{}</ul></body></html>",
                    links
                );
                let _ = req.respond(tiny_http::Response::from_string(page).with_header(
                    tiny_http::Header::from_bytes(&b"Content-Type"[..], &b"text/html; charset=utf-8"[..]).unwrap(),
                ));
            } else if let Some(idx) = url_path.strip_prefix("/f/").and_then(|s| s.parse::<usize>().ok()) {
                if let Some(f) = files.get(idx) {
                    match std::fs::File::open(f) {
                        Ok(mut file) => {
                            let name = f
                                .file_name()
                                .map(|n| n.to_string_lossy().to_string())
                                .unwrap_or_else(|| "file".into());
                            let mut buf = Vec::new();
                            let _ = file.read_to_end(&mut buf);
                            let resp = tiny_http::Response::from_data(buf)
                                .with_header(
                                    tiny_http::Header::from_bytes(
                                        &b"Content-Disposition"[..],
                                        format!("attachment; filename=\"{}\"", name).as_bytes(),
                                    )
                                    .unwrap(),
                                )
                                .with_header(
                                    tiny_http::Header::from_bytes(&b"Content-Type"[..], &b"application/octet-stream"[..]).unwrap(),
                                );
                            let _ = req.respond(resp);
                            continue;
                        }
                        Err(_) => {}
                    }
                }
                let _ = req.respond(tiny_http::Response::from_string("Not found").with_status_code(404));
            } else {
                let _ = req.respond(tiny_http::Response::from_string("Not found").with_status_code(404));
            }
        }
    });
    let url_clone = url.clone();
    *guard = Some(LanServer { stop, url });
    Ok(serde_json::json!({"url": url_clone, "qrSvg": qr_svg(&url_clone)}))
}

#[tauri::command]
pub fn send_to_phone_stop(state: tauri::State<crate::state::AppState>) {
    let mut guard = state.lan.lock().unwrap();
    if let Some(s) = guard.take() {
        s.stop.store(true, Ordering::Relaxed);
        // Wake the server loop so it can exit.
        let _ = std::net::TcpStream::connect(s.url.trim_start_matches("http://").trim_end_matches('/'));
    }
}

fn html_escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}
