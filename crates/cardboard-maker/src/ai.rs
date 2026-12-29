//! Models an object with the AI of the person's choice: the provider gets the Forgeron
//! tools and works until the object is done. Two wire formats cover every provider:
//! Anthropic Messages, and OpenAI Chat Completions, which the others also speak.

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use fm_tools::{Engine, EngineConfig, Registry, ToolContext, ToolOutput};
use serde::Deserialize;
use serde_json::{Value, json};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::mpsc::Sender;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Wire {
    Anthropic,
    OpenAi,
}

pub struct Provider {
    pub id: &'static str,
    pub name: &'static str,
    pub url: &'static str,
    pub wire: Wire,
}

pub const PROVIDERS: [Provider; 6] = [
    Provider {
        id: "anthropic",
        name: "Anthropic (Claude)",
        url: "https://api.anthropic.com/v1",
        wire: Wire::Anthropic,
    },
    Provider {
        id: "openai",
        name: "OpenAI",
        url: "https://api.openai.com/v1",
        wire: Wire::OpenAi,
    },
    Provider {
        id: "gemini",
        name: "Google Gemini",
        url: "https://generativelanguage.googleapis.com/v1beta/openai",
        wire: Wire::OpenAi,
    },
    Provider {
        id: "mistral",
        name: "Mistral",
        url: "https://api.mistral.ai/v1",
        wire: Wire::OpenAi,
    },
    Provider {
        id: "openrouter",
        name: "OpenRouter",
        url: "https://openrouter.ai/api/v1",
        wire: Wire::OpenAi,
    },
    // Ollama, LM Studio, vLLM and any other server speaking the same format.
    Provider {
        id: "custom",
        name: "",
        url: "",
        wire: Wire::OpenAi,
    },
];

/// Where to send the requests.
#[derive(Clone)]
pub struct Target {
    pub wire: Wire,
    pub url: String,
    pub key: String,
}

/// A failure, with a code the page translates and what the provider said.
#[derive(Debug)]
pub struct AiError {
    pub code: &'static str,
    pub detail: String,
}

fn fail(code: &'static str, detail: impl Into<String>) -> AiError {
    AiError {
        code,
        detail: detail.into(),
    }
}

type Result<T> = std::result::Result<T, AiError>;

impl Target {
    pub fn new(provider: &str, custom_url: &str, key: &str) -> Result<Target> {
        let p = PROVIDERS
            .iter()
            .find(|p| p.id == provider)
            .ok_or_else(|| fail("provider", ""))?;
        let url = if p.url.is_empty() { custom_url } else { p.url };
        let url = url.trim().trim_end_matches('/').to_string();
        if !url.starts_with("http://") && !url.starts_with("https://") {
            return Err(fail("url", ""));
        }
        Ok(Target {
            wire: p.wire,
            url,
            key: key.trim().into(),
        })
    }

    /// Send a request, again when the server is busy.
    async fn send(&self, path: &str, body: Option<&Value>) -> Result<Value> {
        let client = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(20))
            .timeout(Duration::from_secs(600))
            // A redirect could take the key elsewhere.
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(|e| fail("network", e.to_string()))?;
        let mut tries = 0;
        loop {
            let url = format!("{}/{path}", self.url);
            let mut r = match body {
                Some(b) => client.post(url).json(b),
                None => client.get(url),
            };
            if self.wire == Wire::Anthropic {
                r = r
                    .header("anthropic-version", "2026-10-21")
                    .header("x-api-key", &self.key);
            } else if !self.key.is_empty() {
                r = r.bearer_auth(&self.key);
            }
            // Say what failed, without the address.
            let resp = r.send().await.map_err(|e| {
                if e.is_builder() {
                    return fail("key", "");
                }
                fail(
                    if e.is_timeout() { "timeout" } else { "network" },
                    e.without_url().to_string(),
                )
            })?;
            let status = resp.status().as_u16();
            let wait = resp
                .headers()
                .get("retry-after")
                .and_then(|v| v.to_str().ok()?.parse::<u64>().ok());
            let text = resp
                .text()
                .await
                .map_err(|e| fail("network", e.without_url().to_string()))?;
            if (200..300).contains(&status) {
                return serde_json::from_str(&text)
                    .map_err(|_| fail("answer", "the answer is not JSON"));
            }
            if (status == 429 || status >= 500) && tries < 4 {
                tries += 1;
                let pause = wait.unwrap_or(1 << tries).min(60);
                tokio::time::sleep(Duration::from_secs(pause)).await;
                continue;
            }
            let v: Value = serde_json::from_str(&text).unwrap_or_default();
            let v = v.get(0).unwrap_or(&v);
            let said = v["error"]["message"]
                .as_str()
                .or(v["message"].as_str())
                .or(v["error"].as_str())
                .map_or_else(|| text.chars().take(300).collect(), String::from);
            let code = match status {
                401 | 403 => "key",
                402 => "credit",
                404 => "missing",
                429 => "limit",
                500.. => "busy",
                _ => "refused",
            };
            return Err(fail(code, format!("{status}: {said}")));
        }
    }

    /// The models this key can use, best first guess first.
    pub async fn models(&self) -> Result<Vec<Value>> {
        let anthropic = self.wire == Wire::Anthropic;
        let path = if anthropic {
            "models?limit=200"
        } else {
            "models"
        };
        let v = self.send(path, None).await?;
        let list = v["data"]
            .as_array()
            .ok_or_else(|| fail("answer", "no list of models"))?;
        // Other things than conversation, by the names providers give them.
        const NOT_CHAT: [&str; 16] = [
            "embed",
            "whisper",
            "tts",
            "audio",
            "image",
            "moderation",
            "realtime",
            "transcribe",
            "dall-e",
            "sora",
            "imagen",
            "veo",
            "ocr",
            "aqa",
            "instruct",
            "search",
        ];
        let mut out: Vec<(i64, Value)> = Vec::new();
        for m in list {
            let Some(id) = m["id"].as_str() else { continue };
            let low = id.to_lowercase();
            let tools = m["supported_parameters"]
                .as_array()
                .is_none_or(|p| p.iter().any(|x| x == "tools"));
            if !tools
                || (self.url.starts_with("https://") && NOT_CHAT.iter().any(|n| low.contains(n)))
            {
                continue;
            }
            let name = m["display_name"]
                .as_str()
                .or(m["name"].as_str())
                .unwrap_or(id);
            out.push((
                m["created"].as_i64().unwrap_or(0),
                json!({ "id": id, "name": name }),
            ));
        }
        if !anthropic {
            out.sort_by_key(|x| std::cmp::Reverse(x.0));
        }
        // The model to propose, when the account has it.
        out.sort_by_key(|x| x.1["id"] != "claude-opus-5-6");
        Ok(out.into_iter().map(|x| x.1).collect())
    }
}

const SYSTEM: &str = "You model low-poly objects that people print flat, cut out, fold and glue in cardboard. \
You work with Forgeron's modeling tools; a program then unfolds your model and adds numbered glue tabs.

What a good cardboard model needs:
- It is recognizable at once. Silhouette and proportions first, then a few strong features. Exaggerate slightly.
- Few faces: 60 to 250 triangles in all. Every edge is folded or glued by hand. No bevels, no rounding, no rivets, no relief under 3% of the size. Cylinders have 8 to 10 sides, spheres are coarse.
- Closed skins. Every part is a closed solid without holes, open borders, inner faces or zero-thickness sheets: thin parts (wings, ears, fins) are real wedges or thin boxes. Call validate_mesh with all_nodes before finishing.
- One connected skin per object where possible: grow limbs, wings, cabins and noses out of the faces of a main volume (extrude, extrude_steps, loop_cut, move). Parts that go through each other are cut out as separate solids and are hard to glue; keep separate parts for wheels and the like, and make them rest against the body rather than cross it.
- Flat faces: quads that are not planar are split into triangles, so keep them planar when you can.
- Color comes from paint_faces with flat palette colors, a handful of them, chosen well. Paint everything. Never use texture mode: details such as windows are painted faces, not relief.

How to work:
- Create a single object. Name it in the language of the request with a short plain name (letters, digits, _ or -): people see it as the title.
- The front faces +Z, +Y is up, and the object rests on y = 0. Sizes are in meters; any scale works, the program resizes.
- Group known steps with batch, then render and look. Compare with what a person would expect, correct, render again. Three or four rounds of looking are enough.
- Finish with unfold to see how it cuts. If there are many tiny pieces, simplify the area.
- When it is done, answer with one or two sentences in the language of the request, saying what you made. Do not offer more.";

/// What the AI may call: modeling only, nothing that touches files.
const TOOLS: [&str; 43] = [
    "guide",
    "create_object",
    "describe",
    "batch",
    "add_node",
    "instance_node",
    "remove_node",
    "set_transform",
    "join_nodes",
    "create_box",
    "create_cylinder",
    "create_cone",
    "create_sphere",
    "create_torus",
    "extrude_outline",
    "lathe",
    "sweep",
    "extrude",
    "extrude_steps",
    "inset",
    "bridge",
    "loop_cut",
    "move",
    "rotate",
    "scale",
    "mirror",
    "delete",
    "merge_vertices",
    "add_vertices",
    "add_face",
    "flip_normals",
    "set_group",
    "get_geometry",
    "validate_mesh",
    "select_faces",
    "face_frame",
    "place_on_face",
    "checkpoint",
    "rollback",
    "undo",
    "paint_faces",
    "render",
    "unfold",
];

/// Requests per order, so that a lost model stops spending.
const MAX_TURNS: usize = 80;
/// Images sent back per answer.
const MAX_IMAGES: usize = 2;

struct Call {
    id: String,
    name: String,
    args: std::result::Result<Value, String>,
}

struct Reply {
    text: String,
    calls: Vec<Call>,
    /// Cut off before the end: not to be run nor kept.
    cut: bool,
    /// To put back in the history, untouched.
    message: Value,
}

/// An object and the conversation that made it, for retouches.
pub struct Session {
    pub engine: Arc<Engine>,
    registry: Arc<Registry>,
    /// Who the history was written with: another model cannot read it.
    with: Option<(String, String)>,
    history: Vec<Value>,
    images: bool,
    tokens: [u64; 2],
}

impl Default for Session {
    fn default() -> Self {
        Session {
            // The engine writes nothing there: none of the tools above touches files.
            engine: Arc::new(Engine::new(EngineConfig::new(std::env::temp_dir()))),
            registry: Arc::new(fm_tools::registry()),
            with: None,
            history: Vec::new(),
            images: true,
            tokens: [0; 2],
        }
    }
}

#[derive(Deserialize)]
pub struct Order {
    pub model: String,
    pub prompt: String,
}

impl Session {
    /// Work on `order`, telling the progress in `tx`. Stops when the receiver goes away.
    pub async fn run(&mut self, target: &Target, order: &Order, tx: &Sender<Value>) -> Result<()> {
        let with = Some((target.url.clone(), order.model.clone()));
        let started = !self.engine.object_names().is_empty();
        if self.with != with {
            self.with = with;
            self.history.clear();
            self.images = true;
        }
        self.tokens = [0; 2];
        let mut prompt = format!("Model this: {}", order.prompt);
        if started {
            prompt = format!(
                "Change the object '{}', which is already modeled, as follows: {}{}",
                self.engine.object_names()[0],
                order.prompt,
                if self.history.is_empty() {
                    "\nStart with describe and render."
                } else {
                    ""
                }
            );
        }
        self.say(prompt);
        let (mut cuts, mut checked) = (0, false);
        for _ in 0..MAX_TURNS {
            let reply = self.ask(target, &order.model).await?;
            if reply.cut {
                cuts += 1;
                if cuts > 2 {
                    return Err(fail("length", ""));
                }
                self.say(
                    "Your last answer was too long and was cut off: nothing of it was done. Go on in smaller steps.".into(),
                );
                continue;
            }
            self.history.push(reply.message);
            if !reply.text.trim().is_empty() {
                let _ = tx.send(json!({ "type": "text", "text": reply.text })).await;
            }
            if reply.calls.is_empty() {
                if self.mesh().is_none() {
                    return Err(fail("nothing", ""));
                }
                // One look at the result before the person gets it.
                if !checked && let Some(p) = self.problems() {
                    checked = true;
                    self.say(p);
                    continue;
                }
                let _ = tx
                    .send(json!({ "type": "done", "input": self.tokens[0], "output": self.tokens[1] }))
                    .await;
                return Ok(());
            }
            let mut results = Vec::new();
            for c in reply.calls {
                let _ = tx
                    .send(json!({ "type": "tool", "name": c.name, "node": c.args.as_ref().ok().and_then(|a| a["node"].as_str()) }))
                    .await;
                let out = self.call(&c).await;
                results.push((c, out));
            }
            self.answer(target.wire, results);
            if let Some(m) = self.mesh() {
                let _ = tx.send(m).await;
            }
        }
        Err(fail("turns", ""))
    }

    /// Drop the conversation, keep the object.
    pub fn forget(&mut self) {
        self.with = None;
    }

    /// The object as the page shows it.
    fn mesh(&self) -> Option<Value> {
        let name = self.engine.object_names().into_iter().next()?;
        let mesh =
            fm_tools::tools::papercraft::prepared(&ToolContext::new(&self.engine), &name).ok()?;
        Some(json!({ "type": "mesh", "name": name.replace('_', " "), "mesh": mesh }))
    }

    fn problems(&self) -> Option<String> {
        let name = self.engine.object_names().into_iter().next()?;
        let args = json!({ "object": name });
        let s = self
            .registry
            .call(&ToolContext::new(&self.engine), "unfold", args)
            .ok()?
            .json;
        let mut found = Vec::new();
        let n = |k: &str| s[k].as_u64().unwrap_or(0);
        if n("open_edges") > 0 {
            found.push(format!(
                "{} edges are open: the skins must be closed (validate_mesh shows where)",
                n("open_edges")
            ));
        }
        if n("glued_edges") > 260 {
            found.push(format!(
                "{} edges to glue by hand is too many: simplify",
                n("glued_edges")
            ));
        }
        (!found.is_empty()).then(|| {
            format!(
                "The unfolding program reports: {}. Fix this if you can, then finish.",
                found.join("; ")
            )
        })
    }

    async fn call(&self, c: &Call) -> std::result::Result<ToolOutput, String> {
        if !TOOLS.contains(&c.name.as_str()) {
            return Err(format!("there is no tool '{}'", c.name));
        }
        let mut args = c.args.clone()?;
        if c.name == "batch"
            && let Some(calls) = args["calls"].as_array()
            && let Some(bad) = calls
                .iter()
                .filter_map(|x| x["tool"].as_str())
                .find(|t| !TOOLS.contains(t))
        {
            return Err(format!("there is no tool '{bad}'"));
        }
        if c.name == "create_object" && !self.engine.object_names().is_empty() {
            return Err("the object already exists: use nodes for its parts".into());
        }
        if args.is_null() {
            args = json!({});
        }
        let (engine, registry, name) = (self.engine.clone(), self.registry.clone(), c.name.clone());
        tokio::task::spawn_blocking(move || {
            registry
                .call(&ToolContext::new(&engine), &name, args)
                .map_err(|e| match &e.hint {
                    Some(h) => format!("{} ({h})", e.message),
                    None => e.message.clone(),
                })
        })
        .await
        .map_err(|e| e.to_string())?
    }

    fn say(&mut self, text: String) {
        self.history
            .push(json!({ "role": "user", "content": text }));
    }

    fn answer(
        &mut self,
        wire: Wire,
        results: Vec<(Call, std::result::Result<ToolOutput, String>)>,
    ) {
        let mut blocks = Vec::new();
        let mut pictures = Vec::new();
        for (c, r) in results {
            let bad = r.is_err();
            let (text, images) = match r {
                Ok(o) => (o.json.to_string(), o.images),
                Err(e) => (format!("Error: {e}"), Vec::new()),
            };
            let images: Vec<String> = images
                .into_iter()
                .take(if self.images { MAX_IMAGES } else { 0 })
                .map(|i| STANDARD.encode(i.png))
                .collect();
            if wire == Wire::Anthropic {
                let mut content = vec![json!({ "type": "text", "text": text })];
                content.extend(images.into_iter().map(|d| {
                    json!({ "type": "image", "source": { "type": "base64", "media_type": "image/png", "data": d } })
                }));
                blocks.push(json!({
                    "type": "tool_result", "tool_use_id": c.id, "is_error": bad, "content": content
                }));
            } else {
                self.history
                    .push(json!({ "role": "tool", "tool_call_id": c.id, "content": text }));
                // Tool messages carry text only: the pictures follow in a message of their own.
                pictures.extend(images.into_iter().map(|d| {
                    json!({ "type": "image_url", "image_url": { "url": format!("data:image/png;base64,{d}") } })
                }));
            }
        }
        if wire == Wire::Anthropic {
            self.history
                .push(json!({ "role": "user", "content": blocks }));
        } else if !pictures.is_empty() {
            let mut content =
                vec![json!({ "type": "text", "text": "Pictures made by the tools:" })];
            content.extend(pictures);
            self.history
                .push(json!({ "role": "user", "content": content }));
        }
    }

    async fn ask(&mut self, t: &Target, model: &str) -> Result<Reply> {
        let tools: Vec<_> = TOOLS.iter().filter_map(|n| self.registry.get(n)).collect();
        if t.wire == Wire::Anthropic {
            let tools: Vec<Value> = tools
                .iter()
                .map(|s| json!({ "name": s.name, "description": s.description, "input_schema": s.input_schema }))
                .collect();
            let v = t
                .send(
                    "messages",
                    Some(&json!({
                        "model": model, "max_tokens": 20000, "system": SYSTEM, "tools": tools,
                        "messages": self.history, "cache_control": { "type": "ephemeral" },
                    })),
                )
                .await?;
            let u = &v["usage"];
            for k in [
                "input_tokens",
                "cache_read_input_tokens",
                "cache_creation_input_tokens",
            ] {
                self.tokens[0] += u[k].as_u64().unwrap_or(0);
            }
            self.tokens[1] += u["output_tokens"].as_u64().unwrap_or(0);
            return anthropic_reply(&v);
        }
        let tools: Vec<Value> = tools
            .iter()
            .map(|s| json!({ "type": "function", "function": { "name": s.name, "description": s.description, "parameters": s.input_schema } }))
            .collect();
        loop {
            let mut messages = vec![json!({ "role": "system", "content": SYSTEM })];
            messages.extend(self.history.iter().cloned());
            let body = json!({ "model": model, "messages": messages, "tools": tools });
            match t.send("chat/completions", Some(&body)).await {
                Ok(v) => {
                    self.tokens[0] += v["usage"]["prompt_tokens"].as_u64().unwrap_or(0);
                    self.tokens[1] += v["usage"]["completion_tokens"].as_u64().unwrap_or(0);
                    return openai_reply(&v);
                }
                // Some models are blind: go on without pictures.
                Err(e) if e.code == "refused" || e.code == "missing" => {
                    let before = self.history.len();
                    self.history
                        .retain(|m| m["role"] != "user" || !m["content"].is_array());
                    self.images = false;
                    if self.history.len() == before {
                        return Err(e);
                    }
                }
                Err(e) => return Err(e),
            }
        }
    }
}

fn anthropic_reply(v: &Value) -> Result<Reply> {
    let blocks = v["content"]
        .as_array()
        .ok_or_else(|| fail("answer", "no content"))?;
    let stop = v["stop_reason"].as_str().unwrap_or_default();
    if stop == "refusal" {
        let why = v["stop_details"]["explanation"].as_str();
        return Err(fail("refusal", why.unwrap_or_default()));
    }
    if stop == "model_context_window_exceeded" {
        return Err(fail("length", ""));
    }
    let mut r = Reply {
        text: String::new(),
        calls: Vec::new(),
        // An empty answer cannot go back in the history either.
        cut: matches!(stop, "max_tokens" | "schema_enforcement_failed") || blocks.is_empty(),
        message: json!({ "role": "assistant", "content": blocks }),
    };
    for b in blocks {
        match b["type"].as_str() {
            Some("text") => r.text += b["text"].as_str().unwrap_or_default(),
            Some("tool_use") if stop == "tool_use" => r.calls.push(Call {
                id: b["id"].as_str().unwrap_or_default().into(),
                name: b["name"].as_str().unwrap_or_default().into(),
                args: Ok(b["input"].clone()),
            }),
            _ => {}
        }
    }
    Ok(r)
}

fn openai_reply(v: &Value) -> Result<Reply> {
    let choice = &v["choices"][0];
    let m = &choice["message"];
    if !m.is_object() {
        let said = v["error"]["message"].as_str().unwrap_or("no message");
        return Err(fail("answer", said));
    }
    let stop = choice["finish_reason"].as_str().unwrap_or_default();
    if stop == "content_filter" || m["refusal"].is_string() {
        return Err(fail("refusal", m["refusal"].as_str().unwrap_or_default()));
    }
    let calls: Vec<Call> = m["tool_calls"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|c| Call {
            id: c["id"].as_str().unwrap_or_default().into(),
            name: c["function"]["name"].as_str().unwrap_or_default().into(),
            args: match &c["function"]["arguments"] {
                Value::String(s) if s.trim().is_empty() => Ok(json!({})),
                Value::String(s) => serde_json::from_str(s)
                    .map_err(|e| format!("the arguments are not valid JSON: {e}")),
                o => Ok(o.clone()),
            },
        })
        .collect();
    let text = m["content"].as_str().unwrap_or_default().to_string();
    Ok(Reply {
        cut: stop == "length" || (calls.is_empty() && text.is_empty()),
        text,
        calls,
        message: m.clone(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::sync::Mutex;

    type Seen = Arc<Mutex<Vec<(String, Value)>>>;

    /// A provider that plays `replies` (status, body) and keeps what it was sent.
    fn provider(replies: Vec<(u16, Value)>) -> (String, Seen) {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/v1", l.local_addr().unwrap());
        let seen: Seen = Default::default();
        let keep = seen.clone();
        std::thread::spawn(move || {
            for (status, body) in replies {
                let (mut s, _) = l.accept().unwrap();
                let (mut data, mut buf) = (Vec::new(), [0; 65536]);
                let (head, len) = loop {
                    let n = s.read(&mut buf).unwrap();
                    data.extend(&buf[..n]);
                    if let Some(i) = data.windows(4).position(|w| w == b"\r\n\r\n") {
                        let head = String::from_utf8_lossy(&data[..i]).to_lowercase();
                        let len = head
                            .split("content-length: ")
                            .nth(1)
                            .and_then(|x| x.lines().next()?.parse().ok())
                            .unwrap_or(0);
                        data.drain(..i + 4);
                        break (head, len);
                    }
                };
                while data.len() < len {
                    let n = s.read(&mut buf).unwrap();
                    data.extend(&buf[..n]);
                }
                let sent = serde_json::from_slice(&data).unwrap_or(Value::Null);
                keep.lock().unwrap().push((head, sent));
                let body = body.to_string();
                write!(s, "HTTP/1.1 {status} X\r\ncontent-length: {}\r\nconnection: close\r\nretry-after: 0\r\n\r\n{body}", body.len()).unwrap();
            }
        });
        (url, seen)
    }

    async fn run(s: &mut Session, wire: Wire, url: &str, prompt: &str) -> (Result<()>, Vec<Value>) {
        let target = Target {
            wire,
            url: url.into(),
            key: "secret".into(),
        };
        let order = Order {
            model: "m".into(),
            prompt: prompt.into(),
        };
        let (tx, mut rx) = tokio::sync::mpsc::channel(1000);
        let r = s.run(&target, &order, &tx).await;
        drop(tx);
        let mut events = Vec::new();
        while let Some(e) = rx.recv().await {
            events.push(e);
        }
        (r, events)
    }

    fn uses(calls: &[(&str, Value)]) -> (u16, Value) {
        let mut content = vec![json!({"type": "thinking", "thinking": "", "signature": "abc"})];
        content.extend(calls.iter().enumerate().map(
            |(i, (n, a))| json!({"type": "tool_use", "id": format!("t{i}"), "name": n, "input": a}),
        ));
        let usage = json!({"input_tokens": 10, "output_tokens": 5, "cache_read_input_tokens": 1});
        (
            200,
            json!({"content": content, "stop_reason": "tool_use", "usage": usage}),
        )
    }

    fn says(t: &str) -> (u16, Value) {
        let content = json!([{"type": "text", "text": t}]);
        (200, json!({"content": content, "stop_reason": "end_turn"}))
    }

    #[tokio::test]
    async fn anthropic_models_an_object_then_retouches_it() {
        let crate_ = json!({"object": "caisse", "size": [1, 1, 1], "center": [0, 0.5, 0]});
        let mut cut = says("half");
        cut.1["stop_reason"] = json!("max_tokens");
        let (url, seen) = provider(vec![
            (529, json!({"error": {"message": "overloaded"}})),
            uses(&[("create_object", json!({"object": "caisse"}))]),
            cut,
            uses(&[
                ("create_box", crate_),
                ("export_glb", json!({"object": "caisse", "path": "x.glb"})),
                ("render", json!({"object": "caisse"})),
            ]),
            says("Voilà."),
            says("Rien à changer."),
        ]);
        let mut s = Session::default();
        let (r, events) = run(&mut s, Wire::Anthropic, &url, "une caisse").await;
        r.unwrap();
        let of = |k: &str| events.iter().filter(|e| e["type"] == k).count();
        assert_eq!((of("tool"), of("mesh"), of("done")), (4, 1, 1));
        let mesh = events.iter().find(|e| e["type"] == "mesh").unwrap();
        assert_eq!(mesh["mesh"]["faces"].as_array().unwrap().len(), 6);

        run(&mut s, Wire::Anthropic, &url, "plus haute")
            .await
            .0
            .unwrap();
        let seen = seen.lock().unwrap();
        let (head, body) = &seen[4];
        assert!(
            head.contains("x-api-key: secret") && head.contains("anthropic-version: 2026-10-21")
        );
        let m = body["messages"].as_array().unwrap();
        // Thinking goes back untouched, the cut answer does not.
        assert_eq!(m[1]["content"][0]["signature"], "abc");
        assert!(!body["messages"].to_string().contains("half"));
        // All results together, in order; what is not a modeling tool is refused.
        let results = m.last().unwrap()["content"].as_array().unwrap();
        let bad: Vec<_> = results
            .iter()
            .map(|r| r["is_error"].as_bool().unwrap())
            .collect();
        assert_eq!(bad, [false, true, false]);
        assert_eq!(results[2]["content"][1]["type"], "image");
        // The history only grows.
        let last = seen[5].1["messages"].as_array().unwrap();
        assert_eq!(&last[..m.len()], &m[..]);
        assert!(
            last.last().unwrap()["content"]
                .as_str()
                .unwrap()
                .contains("plus haute")
        );
    }

    #[tokio::test]
    async fn openai_format_and_a_model_without_eyes() {
        let call = |id: &str, name: &str, args: &str| json!({"id": id, "type": "function", "function": {"name": name, "arguments": args}});
        let msg = |m: Value, why: &str| {
            (
                200,
                json!({"choices": [{"message": m, "finish_reason": why}]}),
            )
        };
        let (url, seen) = provider(vec![
            msg(
                json!({"role": "assistant", "content": null, "tool_calls": [
                    call("a", "create_object", r#"{"object":"cube"}"#), call("b", "create_box", r#"{"object":"cube"}"#),
                    call("c", "create_box", "{oops"), call("d", "render", r#"{"object":"cube"}"#),
                ]}),
                "tool_calls",
            ),
            (
                400,
                json!({"error": {"message": "image input is not supported"}}),
            ),
            msg(json!({"role": "assistant", "content": "Fini."}), "stop"),
        ]);
        let mut s = Session::default();
        let (r, _) = run(&mut s, Wire::OpenAi, &url, "un cube").await;
        r.unwrap();
        let seen = seen.lock().unwrap();
        assert!(seen[0].0.contains("authorization: bearer secret"));
        let m = seen[1].1["messages"].as_array().unwrap();
        let roles: Vec<_> = m.iter().map(|m| m["role"].as_str().unwrap()).collect();
        let want = [
            "system",
            "user",
            "assistant",
            "tool",
            "tool",
            "tool",
            "tool",
            "user",
        ];
        assert_eq!(roles, want);
        assert!(m[5]["content"].as_str().unwrap().contains("not valid JSON"));
        assert_eq!(m[7]["content"][1]["type"], "image_url");
        assert_eq!(seen[2].1["messages"].as_array().unwrap().len(), 7);
    }

    #[tokio::test]
    async fn errors_and_models() {
        let (url, _) = provider(vec![
            (401, json!({"error": {"message": "invalid x-api-key"}})),
            (200, json!({"content": [], "stop_reason": "refusal"})),
            (
                200,
                json!({"data": [{"id": "old"}, {"id": "claude-opus-5-6", "display_name": "Opus"}]}),
            ),
        ]);
        let mut s = Session::default();
        let e = run(&mut s, Wire::Anthropic, &url, "x").await.0.unwrap_err();
        assert_eq!(
            (e.code, e.detail.as_str()),
            ("key", "401: invalid x-api-key")
        );
        let e = run(&mut s, Wire::Anthropic, &url, "x").await.0.unwrap_err();
        assert_eq!(e.code, "refusal");
        let t = Target {
            wire: Wire::Anthropic,
            url,
            key: String::new(),
        };
        let m = t.models().await.unwrap();
        assert_eq!(m[0], json!({"id": "claude-opus-5-6", "name": "Opus"}));
        assert_eq!(m.len(), 2);
        assert!(Target::new("custom", "file:///etc", "").is_err());
    }
}
