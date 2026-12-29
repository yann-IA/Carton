//! The application as the browser sees it.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::process::{Child, Command, Stdio};

struct App(Child);
impl Drop for App {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// Status and body.
fn ask(host: &str, method: &str, path: &str, headers: &str, body: &str) -> (u16, String) {
    let mut s = TcpStream::connect(host).unwrap();
    write!(
        s,
        "{method} {path} HTTP/1.1\r\nconnection: close\r\ncontent-length: {}\r\n{headers}\r\n{body}",
        body.len()
    )
    .unwrap();
    let mut out = String::new();
    s.read_to_string(&mut out).unwrap();
    (out[9..12].parse().unwrap(), out)
}

#[test]
fn only_the_page_can_use_it_and_keys_stay_inside() {
    let dir = std::env::temp_dir().join(format!("cardboard-maker-{}", std::process::id()));
    let config = dir.join("settings.json");
    // A provider with one model.
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let server = format!("http://{}/v1", l.local_addr().unwrap());
    std::thread::spawn(move || {
        for s in l.incoming() {
            let mut s = s.unwrap();
            let n = s.read(&mut [0; 8192]).unwrap();
            assert!(n > 0);
            let b = r#"{"data":[{"id":"mine"}]}"#;
            write!(
                s,
                "HTTP/1.1 200 OK\r\nconnection: close\r\ncontent-length: {}\r\n\r\n{b}",
                b.len()
            )
            .unwrap();
        }
    });

    let mut child = Command::new(env!("CARGO_BIN_EXE_cardboard-maker"))
        .env("CARDBOARD_MAKER_NO_BROWSER", "1")
        .env("CARDBOARD_MAKER_CONFIG", &config)
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut url = String::new();
    BufReader::new(child.stdout.take().unwrap())
        .read_line(&mut url)
        .unwrap();
    let _app = App(child);
    let (host, token) = url
        .trim()
        .strip_prefix("http://")
        .unwrap()
        .split_once('/')
        .unwrap();
    let here = format!("host: {host}\r\n");
    let page = format!("/{token}");

    let (code, html) = ask(host, "GET", &page, &here, "");
    assert_eq!(code, 200);
    assert!(html.contains("window.APP=true") && html.contains("Cardboard Maker"));
    assert_eq!(ask(host, "GET", "/", &here, "").0, 404);
    assert_eq!(ask(host, "GET", &page, "host: evil.example\r\n", "").0, 403);

    let models = format!("{page}api/models");
    let order =
        format!(r#"{{"provider":"custom","url":"{server}","key":"s3cret","remember":true}}"#);
    let evil = format!("{here}origin: http://evil.example\r\n");
    assert_eq!(ask(host, "POST", &models, &evil, &order).0, 403);
    assert_eq!(ask(host, "POST", &models, &here, &order).0, 403);
    assert!(!config.exists());

    let own = format!("{here}origin: http://{host}\r\n");
    let (code, out) = ask(host, "POST", &models, &own, &order);
    assert_eq!(code, 200);
    assert!(out.contains(r#""id":"mine""#), "{out}");
    assert!(std::fs::read_to_string(&config).unwrap().contains("s3cret"));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&config).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }
    let settings = ask(host, "GET", &format!("{page}api/settings"), &here, "").1;
    assert!(settings.contains(&server) && !settings.contains("s3cret"));

    // Unticking the box forgets the key.
    let forget = order.replace("true", "false");
    ask(host, "POST", &models, &own, &forget);
    assert!(!std::fs::read_to_string(&config).unwrap().contains("s3cret"));
    let _ = std::fs::remove_dir_all(dir);
}
