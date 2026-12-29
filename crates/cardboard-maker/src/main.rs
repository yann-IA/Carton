//! Cardboard Maker, the application: a local page in its own window, and the AI that models.

// No console window next to the application.
#![cfg_attr(windows, windows_subsystem = "windows")]

mod ai;
mod server;
mod settings;

use std::process::{Command, Stdio};

fn main() {
    let rt = tokio::runtime::Runtime::new().expect("cannot start");
    rt.block_on(async {
        let server = server::Server::bind()
            .await
            .expect("cannot open a local port");
        println!("{}", server.url);
        if std::env::var_os("CARDBOARD_MAKER_NO_BROWSER").is_none() {
            open(&server.url);
        }
        server.run().await;
    });
}

/// Show the page: in a window of its own with Edge or Chrome, else in the default browser.
fn open(url: &str) {
    let run = |program: &str, args: &[&str]| {
        Command::new(program)
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
    };
    let app = format!("--app={url}");
    if cfg!(windows) {
        for (var, path) in [
            (
                "ProgramFiles(x86)",
                r"Microsoft\Edge\Application\msedge.exe",
            ),
            ("ProgramFiles", r"Microsoft\Edge\Application\msedge.exe"),
            ("ProgramFiles", r"Google\Chrome\Application\chrome.exe"),
        ] {
            if let Some(dir) = std::env::var_os(var) {
                let exe = std::path::Path::new(&dir).join(path);
                if exe.exists() && run(&exe.to_string_lossy(), &[&app]).is_ok() {
                    return;
                }
            }
        }
        let _ = run("rundll32", &["url.dll,FileProtocolHandler", url]);
    } else if cfg!(target_os = "macos") {
        for name in ["Google Chrome", "Microsoft Edge"] {
            if std::path::Path::new(&format!("/Applications/{name}.app")).exists()
                && run("open", &["-na", name, "--args", &app]).is_ok()
            {
                return;
            }
        }
        let _ = run("open", &[url]);
    } else {
        let _ = run("xdg-open", &[url]);
    }
}
