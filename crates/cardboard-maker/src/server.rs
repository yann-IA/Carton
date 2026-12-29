//! The application as a web page served to this computer only. Every address lives under a
//! random token, the Host header must be the loopback address, and requests that act must
//! come from the page itself: other sites open in the browser can do nothing here.

use crate::ai::{Order, PROVIDERS, Session, Target};
use crate::settings::Settings;
use bytes::Bytes;
use http::{Method, Request, Response, StatusCode};
use http_body_util::{BodyExt, Full, Limited, combinators::BoxBody};
use hyper::body::{Frame, Incoming};
use hyper_util::rt::TokioIo;
use serde::Deserialize;
use serde_json::{Value, json};
use std::convert::Infallible;
use std::pin::Pin;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};
use std::time::{Duration, Instant};
use tokio::sync::mpsc;

const PAGE: &str = include_str!("../../../web/cardboard-maker.html");
type Body = BoxBody<Bytes, Infallible>;

/// Taken when free, so that the browser finds the settings of the page again.
const PORT: u16 = 48_617;
/// Time for a closed page to come back (reload) before the application quits.
const LINGER: Duration = Duration::from_secs(15);
/// Time for the first page to open.
const PATIENCE: Duration = Duration::from_secs(300);

pub struct App {
    token: String,
    port: u16,
    settings: Mutex<Settings>,
    session: tokio::sync::Mutex<Session>,
    pages: AtomicUsize,
    last: Mutex<Instant>,
}

/// Counts an open page, or work in progress, while it lives.
struct Busy(Arc<App>);

impl Busy {
    fn new(app: &Arc<App>) -> Busy {
        app.pages.fetch_add(1, Ordering::SeqCst);
        Busy(app.clone())
    }
}

impl Drop for Busy {
    fn drop(&mut self) {
        *lock(&self.0.last) = Instant::now();
        self.0.pages.fetch_sub(1, Ordering::SeqCst);
    }
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// A body fed by a channel.
struct Fed(mpsc::Receiver<Bytes>, #[allow(dead_code)] Option<Busy>);

impl hyper::body::Body for Fed {
    type Data = Bytes;
    type Error = Infallible;
    fn poll_frame(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, Infallible>>> {
        self.0.poll_recv(cx).map(|b| b.map(|b| Ok(Frame::data(b))))
    }
}

pub struct Server {
    listener: tokio::net::TcpListener,
    app: Arc<App>,
    pub url: String,
}

impl Server {
    pub async fn bind() -> std::io::Result<Server> {
        let listener = match tokio::net::TcpListener::bind(("127.0.0.1", PORT)).await {
            Ok(l) => l,
            Err(_) => tokio::net::TcpListener::bind(("127.0.0.1", 0)).await?,
        };
        let port = listener.local_addr()?.port();
        let mut raw = [0u8; 16];
        getrandom::fill(&mut raw).map_err(std::io::Error::other)?;
        let token: String = raw.iter().map(|b| format!("{b:02x}")).collect();
        Ok(Server {
            url: format!("http://127.0.0.1:{port}/{token}/"),
            app: Arc::new(App {
                token,
                port,
                settings: Mutex::new(Settings::load()),
                session: Default::default(),
                pages: AtomicUsize::new(0),
                last: Mutex::new(Instant::now() + PATIENCE),
            }),
            listener,
        })
    }

    /// Serve until the last page is closed.
    pub async fn run(self) {
        let mut tick = tokio::time::interval(Duration::from_secs(1));
        loop {
            tokio::select! {
                _ = tick.tick() => {
                    let idle = self.app.pages.load(Ordering::SeqCst) == 0;
                    if idle && lock(&self.app.last).elapsed() > LINGER {
                        return;
                    }
                }
                accepted = self.listener.accept() => {
                    let Ok((stream, _)) = accepted else { continue };
                    let app = self.app.clone();
                    tokio::spawn(async move {
                        let svc = hyper::service::service_fn(move |req| handle(app.clone(), req));
                        let _ = hyper::server::conn::http1::Builder::new()
                            .serve_connection(TokioIo::new(stream), svc)
                            .await;
                    });
                }
            }
        }
    }
}

fn respond(status: StatusCode, kind: &str, body: Body) -> Response<Body> {
    Response::builder()
        .status(status)
        .header("content-type", kind)
        .header("cache-control", "no-store")
        .header("x-content-type-options", "nosniff")
        .header("referrer-policy", "no-referrer")
        .header("x-frame-options", "DENY")
        .body(body)
        .expect("valid headers")
}

fn full(b: impl Into<Bytes>) -> Body {
    Full::new(b.into()).boxed()
}

fn answer(v: Value) -> Response<Body> {
    respond(StatusCode::OK, "application/json", full(v.to_string()))
}

fn refuse(status: StatusCode) -> Response<Body> {
    respond(status, "text/plain", full(status.to_string()))
}

#[derive(Deserialize)]
struct Ask {
    provider: String,
    #[serde(default)]
    url: String,
    /// Empty: use the one kept for this server.
    #[serde(default)]
    key: String,
    #[serde(default)]
    remember: bool,
    #[serde(default)]
    model: String,
    #[serde(default)]
    prompt: String,
    /// Change the object of the last order.
    #[serde(default)]
    retouch: bool,
}

impl App {
    fn target(&self, a: &Ask) -> Result<Target, Value> {
        let mut t = Target::new(&a.provider, &a.url, &a.key).map_err(|e| told(&e))?;
        if t.key.is_empty() {
            t.key = lock(&self.settings)
                .keys
                .get(&t.url)
                .cloned()
                .unwrap_or_default();
        }
        if t.key.is_empty() && a.provider != "custom" {
            return Err(json!({ "type": "error", "code": "no_key", "detail": "" }));
        }
        Ok(t)
    }

    /// Keep or forget the key, once it is known to work.
    fn keep(&self, a: &Ask, t: &Target) {
        let key = Some(t.key.as_str()).filter(|k| a.remember && !k.is_empty());
        if let Err(e) = lock(&self.settings).set(&t.url, key) {
            eprintln!("cannot save the settings: {e}");
        }
    }
}

fn told(e: &crate::ai::AiError) -> Value {
    json!({ "type": "error", "code": e.code, "detail": e.detail })
}

async fn handle(app: Arc<App>, req: Request<Incoming>) -> Result<Response<Body>, Infallible> {
    let header = |n| req.headers().get(n).and_then(|v| v.to_str().ok());
    let host = format!("127.0.0.1:{}", app.port);
    if header(http::header::HOST) != Some(&host) {
        return Ok(refuse(StatusCode::FORBIDDEN));
    }
    let Some(rest) = req
        .uri()
        .path()
        .strip_prefix('/')
        .and_then(|p| p.strip_prefix(&app.token))
        .and_then(|p| p.strip_prefix('/'))
        .map(String::from)
    else {
        return Ok(refuse(StatusCode::NOT_FOUND));
    };
    let origin = format!("http://{host}");
    if req.method() == Method::GET {
        return Ok(match rest.as_str() {
            "" => {
                // Tells the page that it runs in the application.
                let page = PAGE.replacen("<head>", "<head><script>window.APP=true</script>", 1);
                respond(StatusCode::OK, "text/html; charset=utf-8", full(page))
            }
            "api/settings" => {
                let s = lock(&app.settings);
                answer(json!({
                    "providers": PROVIDERS.iter().map(|p| json!({
                        "id": p.id, "name": p.name, "kept": s.keys.contains_key(p.url)
                    })).collect::<Vec<_>>(),
                    "kept_urls": s.keys.keys().collect::<Vec<_>>(),
                }))
            }
            "api/alive" => {
                let (tx, rx) = mpsc::channel(1);
                tokio::spawn(async move {
                    while tx.send(Bytes::from_static(b": here\n\n")).await.is_ok() {
                        tokio::time::sleep(Duration::from_secs(5)).await;
                    }
                });
                let body = Fed(rx, Some(Busy::new(&app))).boxed();
                respond(StatusCode::OK, "text/event-stream", body)
            }
            _ => refuse(StatusCode::NOT_FOUND),
        });
    }
    if req.method() != Method::POST || header(http::header::ORIGIN) != Some(&origin) {
        return Ok(refuse(StatusCode::FORBIDDEN));
    }
    let Ok(body) = Limited::new(req.into_body(), 1 << 20).collect().await else {
        return Ok(refuse(StatusCode::PAYLOAD_TOO_LARGE));
    };
    let Ok(ask) = serde_json::from_slice::<Ask>(&body.to_bytes()) else {
        return Ok(refuse(StatusCode::BAD_REQUEST));
    };
    let target = match app.target(&ask) {
        Ok(t) => t,
        Err(e) => return Ok(answer(e)),
    };
    Ok(match rest.as_str() {
        "api/models" => match target.models().await {
            Ok(m) => {
                app.keep(&ask, &target);
                answer(json!({ "models": m }))
            }
            Err(e) => answer(told(&e)),
        },
        "api/generate" => {
            let (tx, rx) = mpsc::channel::<Bytes>(64);
            tokio::spawn(generate(app, ask, target, tx));
            respond(
                StatusCode::OK,
                "application/x-ndjson",
                Fed(rx, None).boxed(),
            )
        }
        _ => refuse(StatusCode::NOT_FOUND),
    })
}

/// One JSON object per line, until `done` or `error`. Closing the request stops the work.
async fn generate(app: Arc<App>, ask: Ask, target: Target, out: mpsc::Sender<Bytes>) {
    let _busy = Busy::new(&app);
    let line = |v: &Value| Bytes::from(format!("{v}\n"));
    let Ok(mut session) = app.session.try_lock() else {
        let e = json!({ "type": "error", "code": "already", "detail": "" });
        let _ = out.send(line(&e)).await;
        return;
    };
    if !ask.retouch {
        *session = Session::default();
    }
    app.keep(&ask, &target);
    let order = Order {
        model: ask.model,
        prompt: ask.prompt,
    };
    let (tx, mut rx) = mpsc::channel::<Value>(16);
    let work = async {
        let r = session.run(&target, &order, &tx).await;
        drop(tx);
        r
    };
    let forward = async {
        while let Some(v) = rx.recv().await {
            if out.send(line(&v)).await.is_err() {
                break;
            }
        }
    };
    let stopped = tokio::select! {
        (r, ()) = async { tokio::join!(work, forward) } => {
            if let Err(e) = r {
                let _ = out.send(line(&told(&e))).await;
            }
            false
        }
        () = out.closed() => true,
    };
    if stopped {
        // The conversation may miss answers to its last calls: a retouch starts a new one.
        session.forget();
    }
}
