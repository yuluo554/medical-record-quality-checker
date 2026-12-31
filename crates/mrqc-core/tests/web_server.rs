//! 真实 axum multipart 上传冒烟（feature web）。
#![cfg(feature = "web")]

use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};

use organ_core::json;

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap()
}

fn http(port: u16, req: &[u8]) -> Vec<u8> {
    let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
    s.write_all(req).unwrap();
    let mut buf = Vec::new();
    s.read_to_end(&mut buf).unwrap();
    buf
}

#[test]
fn real_axum_multipart_smoke() {
    let (tx, rx) = std::sync::mpsc::channel::<u16>();
    std::thread::spawn(move || {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .unwrap();
        rt.block_on(async move {
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let port = listener.local_addr().unwrap().port();
            tx.send(port).unwrap();
            axum::serve(listener, mrqc_core::web::build_router())
                .await
                .unwrap();
        });
    });
    let port = rx.recv().unwrap();
    // GET /api/status
    let resp = http(
        port,
        b"GET /api/status HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n",
    );
    let text = String::from_utf8_lossy(&resp).to_string();
    assert!(text.starts_with("HTTP/1.1 200"), "{}", text);
    let body = text.split("\r\n\r\n").nth(1).unwrap_or("");
    let v = json::parse(body).unwrap();
    assert_eq!(v.get("n_rules").unwrap().as_i64(), Some(33));
    // GET /
    let resp = http(
        port,
        b"GET / HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n",
    );
    let text = String::from_utf8_lossy(&resp).to_string();
    assert!(text.starts_with("HTTP/1.1 200"));
    assert!(text.contains("病历内涵质控"));
    assert!(!text.contains("http://") && !text.contains("https://"));
    // docs/redoc disabled
    let resp = http(
        port,
        b"GET /docs HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n",
    );
    assert!(String::from_utf8_lossy(&resp).starts_with("HTTP/1.1 404"));
    // POST /api/check multipart
    let rec = repo_root().join("data/paired/defect_C-LAB-02_01");
    let mut files: Vec<(String, String)> = Vec::new();
    for e in std::fs::read_dir(&rec).unwrap().flatten() {
        let p = e.path();
        if p.extension().and_then(|x| x.to_str()) == Some("txt") {
            files.push((
                p.file_name().unwrap().to_string_lossy().to_string(),
                std::fs::read_to_string(&p).unwrap(),
            ));
        }
    }
    let boundary = "----mrqcsmoketest";
    let mut body = String::new();
    for (name, content) in &files {
        body.push_str(&format!("--{}\r\nContent-Disposition: form-data; name=\"files\"; filename=\"{}\"\r\nContent-Type: text/plain\r\n\r\n", boundary, name));
        body.push_str(content);
        body.push_str("\r\n");
    }
    body.push_str(&format!("--{}--\r\n", boundary));
    let req = format!(
        "POST /api/check HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Type: multipart/form-data; boundary={}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
        boundary,
        body.len(),
        body
    );
    let resp = http(port, req.as_bytes());
    let text = String::from_utf8_lossy(&resp).to_string();
    assert!(
        text.starts_with("HTTP/1.1 200"),
        "{}",
        &text[..text.len().min(400)]
    );
    let json_body = text.split("\r\n\r\n").nth(1).unwrap_or("");
    let data = json::parse(json_body).unwrap();
    assert_eq!(
        data.get("summary")
            .unwrap()
            .get("overall")
            .unwrap()
            .as_str(),
        Some("fail")
    );
    assert_eq!(
        data.get("summary")
            .unwrap()
            .get("n_rules")
            .unwrap()
            .as_i64(),
        Some(33)
    );
    let findings = data.get("findings").unwrap().as_array().unwrap();
    assert!(findings
        .iter()
        .any(|f| f.get("status").unwrap().as_str() != Some("pass")));
}
