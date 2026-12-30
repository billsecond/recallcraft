//! Ollama, on this computer: the models it has, and asking one.
//!
//! Always `127.0.0.1`, whatever the settings or the environment say: no other address can be
//! given, no proxy is used, and a redirect isn't followed. Its answers are read with a limit on
//! their size, a line at a time, so asking can be given up between them.

use std::io::{BufRead, BufReader, Read};
use std::time::Duration;

use serde::Deserialize;
use serde_json::{Value, json};

/// The most read of an answer that isn't written a piece at a time.
const MAX_ANSWER: u64 = 8 * 1024 * 1024;
/// The most read of a line of an answer, and of all of it.
const MAX_LINE: u64 = 1024 * 1024;
const MAX_STREAM: u64 = 64 * 1024 * 1024;
/// The longest text kept of an answer.
const MAX_TEXT: usize = 400_000;
/// A model is given at most this much to read at once (tokens): more takes a lot of the graphics
/// card's memory.
const MAX_CONTEXT: u64 = 65_536;
/// Loading a large model from the disk for the first time takes minutes.
const LOADING: Duration = Duration::from_secs(15 * 60);

/// Why there's no answer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Problem {
    /// Nothing answers on Ollama's port.
    NotRunning,
    /// It has no model that can write (or not the one chosen, named).
    NoModel(Option<String>),
    /// It was given up.
    Stopped,
    Failed(String),
}

impl std::fmt::Display for Problem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Problem::NotRunning => f.write_str("Ollama isn't running on this computer"),
            Problem::NoModel(None) => f.write_str("Ollama has no language model yet"),
            Problem::NoModel(Some(m)) => write!(f, "Ollama doesn't have the model {m}"),
            Problem::Stopped => f.write_str("stopped"),
            Problem::Failed(why) => f.write_str(why),
        }
    }
}

/// A language model Ollama has.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Model {
    pub name: String,
    /// Its file's size.
    pub bytes: u64,
    /// It can think before it answers (and is asked not to: it's much quicker).
    pub thinks: bool,
    /// The most it can read at once (tokens).
    pub context: u64,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Tags {
    models: Vec<Tag>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Tag {
    name: String,
    size: u64,
    modified_at: String,
    capabilities: Vec<String>,
    /// Said of a model that runs on someone else's computer.
    remote_host: String,
    remote_model: String,
    details: Details,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Details {
    context_length: u64,
}

/// The models that can write and that run here, the latest got first.
fn usable(tags: Tags) -> Vec<Model> {
    let mut list: Vec<(String, Model)> = tags
        .models
        .into_iter()
        .take(1000)
        .filter(|t| !t.name.is_empty() && t.name.len() < 200)
        .filter(|t| t.remote_host.is_empty() && t.remote_model.is_empty() && !is_cloud(&t.name))
        // (An older Ollama doesn't say what a model can do: those that only compare texts are
        // known by their names.)
        .filter(|t| if t.capabilities.is_empty() { !t.name.contains("embed") } else { t.capabilities.iter().any(|c| c == "completion") })
        .map(|t| {
            let m = Model { bytes: t.size, thinks: t.capabilities.iter().any(|c| c == "thinking"), context: t.details.context_length, name: t.name };
            (t.modified_at, m)
        })
        .collect();
    list.sort_by(|a, b| b.0.cmp(&a.0));
    list.into_iter().map(|(_, m)| m).collect()
}

/// Whether a model's name says it runs on Ollama's computers rather than here.
fn is_cloud(name: &str) -> bool {
    name.rsplit(':').next().is_some_and(|tag| tag == "cloud" || tag.ends_with("-cloud"))
}

/// Ollama on this computer.
#[derive(Clone, Debug)]
pub struct Assistant {
    port: u16,
}

impl Assistant {
    pub fn new(port: u16) -> Assistant {
        Assistant { port }
    }

    fn url(&self, path: &str) -> String {
        format!("http://127.0.0.1:{}{path}", self.port)
    }

    fn agent(answer_in: Duration) -> ureq::Agent {
        let config = ureq::Agent::config_builder()
            // Never through a proxy, nor on to where a redirect says: this computer only.
            .proxy(None)
            .max_redirects(0)
            .http_status_as_error(false)
            .user_agent("RecallCraft")
            .timeout_connect(Some(Duration::from_secs(2)))
            .timeout_recv_response(Some(answer_in))
            .timeout_per_read(Some(answer_in))
            .build();
        ureq::Agent::new_with_config(config)
    }

    /// The language models it has, the latest got first.
    pub fn models(&self) -> Result<Vec<Model>, Problem> {
        let mut r = Self::agent(Duration::from_secs(10)).get(self.url("/api/tags")).call().map_err(problem)?;
        if r.status() != 200 {
            return Err(Problem::Failed(format!("Ollama answered with error {}", r.status().as_u16())));
        }
        let text = r.body_mut().with_config().limit(MAX_ANSWER).read_to_string().map_err(problem)?;
        let tags: Tags = serde_json::from_str(&text).map_err(|e| Problem::Failed(format!("Ollama's list of models can't be read: {e}")))?;
        Ok(usable(tags))
    }

    /// The model to use: the one the owner chose, else the latest got.
    pub fn choose(&self, wanted: &str) -> Result<Model, Problem> {
        pick(self.models()?, wanted)
    }

    /// Asks a model: what it's told to do, then what's said in turn (whether it's the owner's
    /// question, and the text). `shape` is the JSON it's to answer in, if any. `so_far` gets the answer as it grows;
    /// asking is given up when it says so (false).
    pub fn chat(
        &self,
        m: &Model,
        system: &str,
        said: &[(bool, String)],
        shape: Option<&Value>,
        so_far: &mut dyn FnMut(&str) -> bool,
    ) -> Result<String, Problem> {
        let body = request(m, system, said, shape).to_string();
        let mut r =
            Self::agent(LOADING).post(self.url("/api/chat")).header("Content-Type", "application/json").send(body.as_bytes()).map_err(problem)?;
        if r.status() != 200 {
            let text = r.body_mut().with_config().limit(MAX_ANSWER).read_to_string().unwrap_or_default();
            let why = serde_json::from_str::<Value>(&text).ok().and_then(|v| Some(v.get("error")?.as_str()?.to_string()));
            let code = r.status().as_u16();
            return Err(match why {
                Some(w) => Problem::Failed(format!("Ollama: {}", recallcraft_model::call::clip(&w, 300))),
                None => Problem::Failed(format!("Ollama answered with error {code}")),
            });
        }
        read_stream(r.body_mut().with_config().limit(MAX_STREAM).reader(), so_far)
    }
}

fn pick(models: Vec<Model>, wanted: &str) -> Result<Model, Problem> {
    let w = wanted.trim();
    if w.is_empty() {
        return models.into_iter().next().ok_or(Problem::NoModel(None));
    }
    models
        .into_iter()
        .find(|m| m.name == w || m.name.strip_suffix(":latest") == Some(w))
        .ok_or_else(|| Problem::NoModel(Some(recallcraft_model::call::clip(w, 120))))
}

/// About how many tokens a text is. (English is about four letters a token; names, times and
/// numbers are fewer. Too many is safer than too few: what doesn't fit is cut off unsaid.)
pub fn tokens(chars: usize) -> u64 {
    u64::try_from(chars / 3).unwrap_or(u64::MAX).saturating_add(16)
}

impl Model {
    /// The most this model is given to read and write at once (tokens).
    pub fn room(&self) -> u64 {
        if self.context == 0 { 8192 } else { self.context.clamp(2048, MAX_CONTEXT) }
    }

    /// The letters of transcript that fit, leaving `keep` tokens for everything else.
    pub fn letters(&self, keep: u64) -> usize {
        usize::try_from(self.room().saturating_sub(keep).max(512).saturating_mul(3)).unwrap_or(usize::MAX)
    }
}

/// What a model is allowed to write (tokens).
pub const WRITES: u64 = 4096;

fn request(m: &Model, system: &str, said: &[(bool, String)], shape: Option<&Value>) -> Value {
    let mut messages = vec![json!({ "role": "system", "content": system })];
    messages.extend(said.iter().map(|(owner, t)| json!({ "role": if *owner { "user" } else { "assistant" }, "content": t })));
    let chars: usize = system.len() + said.iter().map(|(_, t)| t.len()).sum::<usize>();
    // Only as much room as this needs, in steps, so the model isn't loaded again for each.
    let need = tokens(chars).saturating_add(WRITES);
    let room = [8192, 16_384, 32_768].into_iter().find(|r| need <= *r).unwrap_or(MAX_CONTEXT).min(m.room());
    let mut v = json!({
        "model": m.name,
        "messages": messages,
        "stream": true,
        "options": { "num_ctx": room, "num_predict": WRITES, "temperature": 0.2 },
    });
    if let Some(o) = v.as_object_mut() {
        if let Some(s) = shape {
            o.insert("format".into(), s.clone());
        }
        // Only said to a model that can: others refuse it.
        if m.thinks {
            o.insert("think".into(), Value::Bool(false));
        }
    }
    v
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Piece {
    message: Message,
    done: bool,
    done_reason: String,
    error: String,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Message {
    content: String,
}

/// Reads an answer written a piece at a time (a line of JSON each).
fn read_stream(from: impl Read, so_far: &mut dyn FnMut(&str) -> bool) -> Result<String, Problem> {
    let mut from = BufReader::new(from);
    let mut out = String::new();
    loop {
        let mut line = Vec::new();
        let n = from.by_ref().take(MAX_LINE).read_until(b'\n', &mut line).map_err(|e| Problem::Failed(format!("Ollama stopped answering: {e}")))?;
        if n == 0 {
            return Err(Problem::Failed("Ollama stopped before its answer was finished".into()));
        }
        let Ok(p) = serde_json::from_slice::<Piece>(&line) else { continue };
        if !p.error.is_empty() {
            return Err(Problem::Failed(format!("Ollama: {}", recallcraft_model::call::clip(&p.error, 300))));
        }
        out.push_str(&p.message.content);
        if out.len() > MAX_TEXT {
            return Err(Problem::Failed("the answer went on and on, so it was stopped".into()));
        }
        if !so_far(&out) {
            return Err(Problem::Stopped);
        }
        if p.done {
            if p.done_reason == "length" {
                log::info!("the model's answer was as long as it may be: it may be cut short");
            }
            return Ok(out);
        }
    }
}

fn problem(e: ureq::Error) -> Problem {
    match e {
        ureq::Error::ConnectionFailed | ureq::Error::HostNotFound => Problem::NotRunning,
        ureq::Error::Io(io) if io.kind() == std::io::ErrorKind::ConnectionRefused => Problem::NotRunning,
        ureq::Error::Timeout(ureq::Timeout::Connect) => Problem::NotRunning,
        ureq::Error::Timeout(_) => Problem::Failed("Ollama didn't answer in time".into()),
        other => Problem::Failed(format!("asking Ollama didn't work: {other}")),
    }
}

#[cfg(test)]
mod tests {
    use std::io::Write;
    use std::net::TcpListener;

    use super::*;

    #[test]
    fn only_models_that_write_and_run_here_are_used() {
        let tags: Tags = serde_json::from_str(
            r#"{"models":[
                {"name":"compare:v1","modified_at":"2026-11-16T12:00:00Z","capabilities":["embedding"]},
                {"name":"older:7b","modified_at":"2026-01-01T12:00:00Z","size":5,"capabilities":["completion"]},
                {"name":"newer:35b","modified_at":"2026-11-05T10:00:00Z","size":9,"capabilities":["completion","thinking"],"details":{"context_length":262144}},
                {"name":"huge:cloud","modified_at":"2026-12-01T12:00:00Z","capabilities":["completion"]},
                {"name":"huge:480b-cloud","modified_at":"2026-12-01T12:00:00Z","capabilities":["completion"]},
                {"name":"far","modified_at":"2026-12-01T12:00:00Z","capabilities":["completion"],"remote_host":"https://example.com"},
                {"name":"plain:latest","modified_at":"2025-01-01T12:00:00Z"},
                {"name":"some-embed","modified_at":"2025-01-01T12:00:00Z"},
                {}
            ]}"#,
        )
        .unwrap();
        let m = usable(tags);
        assert_eq!(m.iter().map(|m| m.name.as_str()).collect::<Vec<_>>(), ["newer:35b", "older:7b", "plain:latest"]);
        assert!(m[0].thinks && !m[1].thinks);
        assert_eq!((m[0].room(), m[1].room()), (MAX_CONTEXT, 8192));
        // The one chosen, else the latest.
        assert_eq!(pick(m.clone(), "").unwrap().name, "newer:35b");
        assert_eq!(pick(m.clone(), " plain ").unwrap().name, "plain:latest");
        assert_eq!(pick(m, "huge:cloud"), Err(Problem::NoModel(Some("huge:cloud".into()))), "never one that runs elsewhere, even when asked for");
        assert_eq!(pick(vec![], ""), Err(Problem::NoModel(None)));
    }

    #[test]
    fn what_is_asked_says_how_much_room_and_not_to_think() {
        let thinker = Model { name: "a".into(), thinks: true, context: 262_144, bytes: 0 };
        let v = request(&thinker, "Do this.", &[(true, "Hello".into()), (false, "Hi".into())], Some(&json!({"type":"object"})));
        assert_eq!(v["think"], json!(false));
        assert_eq!(v["options"]["num_ctx"], json!(8192));
        assert_eq!((v["messages"][1]["role"].as_str(), v["messages"][2]["role"].as_str()), (Some("user"), Some("assistant")));
        assert_eq!(v["format"]["type"], "object");
        let plain = Model { name: "b".into(), context: 131_072, ..Model::default() };
        let v = request(&plain, "", &[(true, "x".repeat(60_000))], None);
        assert!(v.get("think").is_none() && v.get("format").is_none());
        assert_eq!(v["options"]["num_ctx"], json!(32_768));
        let small = Model { name: "c".into(), context: 4096, ..Model::default() };
        assert_eq!(request(&small, "", &[(true, "x".repeat(60_000))], None)["options"]["num_ctx"], json!(4096));
        assert!(small.letters(100_000) > 0);
    }

    #[test]
    fn an_answer_is_read_as_it_is_written_and_can_be_given_up() {
        let text = "{\"message\":{\"content\":\"He\"}}\nnot json\n{\"message\":{\"content\":\"llo\"},\"done\":true,\"done_reason\":\"stop\"}\n";
        let mut seen = Vec::new();
        let got = read_stream(text.as_bytes(), &mut |s| {
            seen.push(s.to_string());
            true
        });
        assert_eq!(got.as_deref(), Ok("Hello"));
        assert_eq!(seen, ["He", "Hello"]);
        assert_eq!(read_stream(text.as_bytes(), &mut |_| false), Err(Problem::Stopped));
        assert!(matches!(read_stream(&b"{\"message\":{\"content\":\"He\"}}\n"[..], &mut |_| true), Err(Problem::Failed(_))), "cut short");
        assert!(matches!(read_stream(&b"{\"error\":\"no room\"}\n"[..], &mut |_| true), Err(Problem::Failed(e)) if e.contains("no room")));
        assert!(matches!(read_stream(&b""[..], &mut |_| true), Err(Problem::Failed(_))));
    }

    /// Answers one request with `answer` on a port of its own.
    fn answering(answer: String) -> (Assistant, std::thread::JoinHandle<String>) {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        let t = std::thread::spawn(move || {
            let (mut s, _) = l.accept().unwrap();
            let mut got = Vec::new();
            let mut buf = [0u8; 4096];
            // The head, then as much body as it says.
            loop {
                let n = s.read(&mut buf).unwrap();
                got.extend_from_slice(&buf[..n]);
                let text = String::from_utf8_lossy(&got).to_lowercase();
                if let Some(head) = text.find("\r\n\r\n") {
                    let long = text.split("content-length: ").nth(1).and_then(|x| x.split("\r\n").next()?.parse::<usize>().ok()).unwrap_or(0);
                    if got.len() >= head + 4 + long {
                        break;
                    }
                }
                if n == 0 {
                    break;
                }
            }
            s.write_all(answer.as_bytes()).unwrap();
            String::from_utf8_lossy(&got).to_string()
        });
        (Assistant::new(port), t)
    }

    #[test]
    fn it_asks_this_computer_and_goes_nowhere_else() {
        let body = "{\"message\":{\"content\":\"Yes.\"},\"done\":true}\n";
        let (a, t) = answering(format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()));
        let m = Model { name: "m".into(), ..Model::default() };
        assert_eq!(a.chat(&m, "s", &[(true, "q".into())], None, &mut |_| true).as_deref(), Ok("Yes."));
        let asked = t.join().unwrap();
        assert!(asked.starts_with("POST /api/chat HTTP/1.1\r\n"), "{asked}");
        // A redirect isn't followed.
        let (a, t) =
            answering("HTTP/1.1 307 Temporary Redirect\r\nLocation: http://example.com/\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".into());
        assert!(matches!(a.chat(&m, "s", &[(true, "q".into())], None, &mut |_| true), Err(Problem::Failed(_))));
        t.join().unwrap();
        // An error says why.
        let why = "{\"error\":\"model 'm' not found\"}";
        let (a, t) = answering(format!("HTTP/1.1 404 Not Found\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{why}", why.len()));
        assert_eq!(a.chat(&m, "s", &[], None, &mut |_| true), Err(Problem::Failed("Ollama: model 'm' not found".into())));
        t.join().unwrap();
    }

    #[test]
    fn nothing_there_says_so() {
        // A port nothing listens on: taken, and let go.
        let port = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        assert_eq!(Assistant::new(port).models(), Err(Problem::NotRunning));
    }
}
