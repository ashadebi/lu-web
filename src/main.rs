// LU Web — original web interface inspired by the Locally Uncensored desktop GUI layout.
// No code or assets from the upstream AGPL repo are used; this is a clean-room
// frontend + proxy over the local Ollama and ComfyUI services on your-server.
use axum::{
    body::Body,
    extract::{DefaultBodyLimit, Path, Query, Request, State},
    http::{header, HeaderMap, StatusCode},
    middleware::{self, Next},
    response::{Html, IntoResponse, Response},
    routing::{get, post},
    Json, Router,
};
use base64::{engine::general_purpose::STANDARD, Engine};
use futures_util::StreamExt;
use serde::Deserialize;
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    io::Write as IoWrite,
    path::{Path as FsPath, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    time::{SystemTime, UNIX_EPOCH},
};

#[derive(Clone)]
struct App {
    token: String,
    client: reqwest::Client,
    comfy: String,
    ollama: String,
    betelgeuse: String,
    glimmer: String,
    qwensploit: String,
    output_dir: PathBuf,
    input_dir: PathBuf,
    models_dir: PathBuf,
    agent_workspace: PathBuf,
    agent_sessions: PathBuf,
    agent_audit: PathBuf,
    agent_runs: Arc<Mutex<HashMap<String, Arc<AgentRun>>>>,
    hermes_lock: Arc<tokio::sync::Mutex<()>>,
}

const WAN_NEG: &str = "色调艳丽，过曝，静态，细节模糊不清，字幕，风格，作品，画作，画面，静止，整体发灰，最差质量，低质量，JPEG压缩残留，丑陋的，残缺的，多余的手指，画得不好的手部，画得不好的脸部，畸形的，毁容的，形态畸形的肢体，手指融合，静止不动的画面，杂乱的背景，三条腿，背景人很多，倒着走";

/// Betelgeuse (llama.cpp fork, expert-streaming MoE) serves one model:
/// Qwen4-35B-A3B abliterated UD-IQ4_XS + Sagittarius-A DFlash2 draft,
/// OpenAI-compatible API on localhost only. LU Web is its only gateway.
const BETEL_MODEL_ID: &str = "betelgeuse:qwen4-35b-a3b-abliterated";
const BETEL_LABEL: &str = "Qwen4-35B-A3B abliterated (Betelgeuse, ctx 32768)";
const BETEL_SERVICE: &str = "betelgeuse";
const BETEL_CTX: usize = 32768;

/// Muse Glimmer 1.5 30B Uncensored IQ4_XS + BF16 vision projector
/// (AtomicChat GGUF, SHA256-verified), served by a stock llama.cpp
/// llama-server on localhost only. LU Web is its only gateway; the
/// service is started on first chat and stopped before Ollama chat /
/// Betelgeuse chat / ComfyUI generate (VRAM is mutually exclusive).
const GLIMMER_MODEL_ID: &str = "llama.cpp:muse-glimmer-1.5-30b-uncensored";
const GLIMMER_LABEL: &str = "Muse Glimmer 1.5 30B Uncensored IQ4_XS + Vision (llama.cpp, ctx 8192)";
const GLIMMER_SERVICE: &str = "muse-glimmer";
/// VRAM ceiling (~20.0/20.5 GB at ctx 8192): do not raise. The agent
/// context manager compacts aggressively for this backend instead.
const GLIMMER_CTX: usize = 8192;
/// IQ4_XS gguf + BF16 mmproj, bytes on disk.
const GLIMMER_SIZE: u64 = 15_218_454_464 + 3_852_786_720;

/// Qwensploit V2 27B CyberSecurity IQ4_XS + BF16 vision projector
/// (bartowski GGUF of xtools-at/Qwensploit-V2-27B-CyberSecurity-Qwen3.8,
/// SHA256-verified), served by the same llama.cpp llama-server build
/// on localhost only, ctx 32768 for agent work (raised 2026-12-20 from
/// 16384 after a real agent session died at 16397 tokens; measured
/// VRAM 18.6-18.7/20.5 GB at ctx 32768, margin ~1.8 GB).
const QWEN_MODEL_ID: &str = "llama.cpp:qwensploit-v2-27b-cybersecurity";
const QWEN_LABEL: &str = "Qwensploit V2 27B CyberSecurity IQ4_XS (llama.cpp, ctx 32768)";
const QWEN_SERVICE: &str = "qwensploit";
const QWEN_CTX: usize = 32768;
/// Ollama agent num_ctx (set in agent_model_call).
const OLLAMA_AGENT_CTX: usize = 16384;
/// IQ4_XS gguf + BF16 mmproj, bytes on disk.
const QWEN_SIZE: u64 = 15_475_954_176 + 931_148_512;

/// Hermes engine models (2026-12-21): Hermes needs >=64000 context, so
/// every Hermes model runs a dedicated ctx-65536 variant with
/// anti-repetition sampling (temp 0.6, repeat-penalty 1.05,
/// presence-penalty 0.5, output cap 6144/turn; llama.cpp backends also
/// DRY 0.8 + reasoning budget 2048). llama.cpp-family: separate
/// no-vision services qwensploit-hermes:8194 / betelgeuse-hermes:8195 /
/// muse-glimmer-hermes:8196. Ollama: derived `lu-hermes:*` models
/// (hermes/modelfiles/) because Ollama /v1 ignores options.num_ctx and
/// the global OLLAMA_CONTEXT_LENGTH stays 32768 for chat/native.
/// Picker models NOT in this map are honestly unsupported on Hermes
/// (native ctx <64000 and/or no tool capability): qwen3-14b-abliterated
/// + qwen3:8b (ctx 40960), dolphin3-uncensored (32768, no tools),
/// qwen2.5vl:7b (no tools), qwen2.5-coder:7b (32768). The UI disables
/// them when Hermes is selected; the server rejects them too.
/// Returns (hermes provider, hermes model id, llama service+port).
fn hermes_target(model: &str) -> Option<(&'static str, &'static str, Option<(&'static str, u16)>)> {
    Some(match model {
        QWEN_MODEL_ID => ("qwensploit", "qwensploit-v2-27b-cybersecurity",
                          Some(("qwensploit-hermes", 8194))),
        BETEL_MODEL_ID => ("betelgeuse", "qwen4-35b-a3b-abliterated",
                           Some(("betelgeuse-hermes", 8195))),
        GLIMMER_MODEL_ID => ("glimmer", "muse-glimmer-1.5-30b-uncensored",
                             Some(("muse-glimmer-hermes", 8196))),
        "qwen3-coder:30b" => ("ollama-lu", "lu-hermes:qwen3-coder-30b", None),
        "huihui_ai/qwen3-coder-abliterated:latest" =>
            ("ollama-lu", "lu-hermes:qwen3-coder-abliterated", None),
        "deepseek-heretic:latest" => ("ollama-lu", "lu-hermes:deepseek-heretic", None),
        "qwen3.6:27b" => ("ollama-lu", "lu-hermes:qwen3-6-27b", None),
        _ => return None,
    })
}

fn env_or(k: &str, d: &str) -> String {
    std::env::var(k).unwrap_or_else(|_| d.to_string())
}

#[tokio::main]
async fn main() {
    let token = std::env::var("LU_TOKEN").unwrap_or_default();
    if token.len() < 16 {
        eprintln!("LU_TOKEN env wajib diisi (min 16 char)");
        std::process::exit(1);
    }
    let bind = env_or("LU_BIND", "127.0.0.1:8190");
    let app = Arc::new(App {
        token,
        client: reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(120))
            .build()
            .unwrap(),
        comfy: env_or("COMFY_URL", "http://127.0.0.1:8188"),
        ollama: env_or("OLLAMA_URL", "http://127.0.0.1:11435"),
        betelgeuse: env_or("BETELGEUSE_URL", "http://127.0.0.1:8191"),
        glimmer: env_or("GLIMMER_URL", "http://127.0.0.1:8192"),
        qwensploit: env_or("QWENSPLOIT_URL", "http://127.0.0.1:8193"),
        output_dir: PathBuf::from(env_or("COMFY_OUTPUT", "/opt/comfyui/output")),
        input_dir: PathBuf::from(env_or("COMFY_INPUT", "/opt/comfyui/input")),
        models_dir: PathBuf::from(env_or("COMFY_MODELS", "/opt/comfyui/models")),
        agent_workspace: PathBuf::from(env_or("AGENT_WORKSPACE", "/opt/lu-web/agent-workspace")),
        agent_sessions: PathBuf::from(env_or("AGENT_SESSIONS", "/opt/lu-web/agent-sessions")),
        agent_audit: PathBuf::from(env_or("AGENT_AUDIT", "/opt/lu-web/agent-audit.log")),
        agent_runs: Arc::new(Mutex::new(HashMap::new())),
        hermes_lock: Arc::new(tokio::sync::Mutex::new(())),
    });
    let _ = std::fs::create_dir_all(&app.agent_workspace);
    let _ = std::fs::create_dir_all(&app.agent_sessions);
    ensure_brain(&app);
    let api = Router::new()
        .route("/api/status", get(status))
        .route("/api/models", get(models))
        // 32 MiB: chat may carry one vision image as a data URI
        // (server-side validation caps decoded image size far below this).
        .route("/api/chat", post(chat).layer(DefaultBodyLimit::max(32 * 1024 * 1024)))
        .route("/api/load-model", post(load_model))
        .route("/api/generate", post(generate))
        .route("/api/job/{id}", get(job))
        .route("/api/upload", post(upload))
        .route("/api/free", post(free_vram))
        .route("/api/gallery", get(gallery))
        .route("/api/agent/info", get(agent_info))
        .route("/api/agent/run", post(agent_run))
        .route("/api/agent/sessions", get(agent_sessions))
        .route("/api/agent/session/{id}", get(agent_session))
        .route("/api/agent/session/{id}/approve", post(agent_approve))
        .route("/api/agent/session/{id}/stop", post(agent_stop))
        .route("/api/agent/audit", get(agent_audit))
        .route("/api/agent/brain", get(agent_brain_list))
        .route("/api/agent/brain/{*file}", get(agent_brain_get).put(agent_brain_put))
        .route("/api/agent/memory/search", get(agent_memory_search))
        .route("/api/agent/mikrotik/devices", get(mikrotik_devices).post(mikrotik_device_upsert))
        .route("/api/agent/mikrotik/devices/{name}", axum::routing::delete(mikrotik_device_delete))
        .route("/api/agent/mikrotik/devices/{name}/test", post(mikrotik_device_test))
        .route("/media/{*path}", get(media))
        .route_layer(middleware::from_fn_with_state(app.clone(), auth));
    let router = Router::new()
        .route("/", get(|| async { Html(include_str!("../static/index.html")) }))
        .merge(api)
        .with_state(app);
    let listener = tokio::net::TcpListener::bind(&bind).await.unwrap();
    println!("lu-web listening on {bind}");
    axum::serve(listener, router).await.unwrap();
}

async fn auth(State(app): State<Arc<App>>, req: Request, next: Next) -> Response {
    let header_ok = req
        .headers()
        .get("x-lu-token")
        .and_then(|v| v.to_str().ok())
        .map(|v| v == app.token)
        .unwrap_or(false);
    let query_ok = req
        .uri()
        .query()
        .map(|q| {
            q.split('&').any(|p| {
                p.strip_prefix("token=").map(|v| v == app.token).unwrap_or(false)
            })
        })
        .unwrap_or(false);
    if header_ok || query_ok {
        next.run(req).await
    } else {
        (StatusCode::UNAUTHORIZED, Json(json!({"error":"unauthorized"}))).into_response()
    }
}

fn err(code: StatusCode, msg: impl Into<String>) -> Response {
    (code, Json(json!({"error": msg.into()}))).into_response()
}

async fn get_json(app: &App, url: &str) -> Option<Value> {
    app.client.get(url).send().await.ok()?.json().await.ok()
}

fn gpu_info() -> Value {
    let out = std::process::Command::new("nvidia-smi")
        .args([
            "--query-gpu=name,memory.used,memory.total,utilization.gpu,temperature.gpu,power.draw",
            "--format=csv,noheader,nounits",
        ])
        .output();
    if let Ok(o) = out {
        let s = String::from_utf8_lossy(&o.stdout).trim().to_string();
        let p: Vec<&str> = s.split(',').map(|x| x.trim()).collect();
        if p.len() >= 6 {
            return json!({"name":p[0],"vram_used_mib":p[1].parse::<i64>().unwrap_or(0),
                "vram_total_mib":p[2].parse::<i64>().unwrap_or(0),
                "util_pct":p[3].parse::<i64>().unwrap_or(0),
                "temp_c":p[4].parse::<i64>().unwrap_or(0),"power_w":p[5]});
        }
    }
    json!(null)
}

fn service_active(name: &str) -> bool {
    std::process::Command::new("systemctl")
        .args(["is-active", "--quiet", name])
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

async fn status(State(app): State<Arc<App>>) -> Response {
    let comfy_stats = get_json(&app, &format!("{}/system_stats", app.comfy)).await;
    let queue = get_json(&app, &format!("{}/queue", app.comfy)).await;
    let ollama_ver = get_json(&app, &format!("{}/api/version", app.ollama)).await;
    let ps = get_json(&app, &format!("{}/api/ps", app.ollama)).await;
    let betel_health = betelgeuse_healthy(&app).await;
    let glimmer_health = glimmer_healthy(&app).await;
    let qwen_health = qwensploit_healthy(&app).await;
    let kali_health = kali_healthy().await;
    Json(json!({
        "betelgeuse": {"ok": betel_health,
            "service": service_active(BETEL_SERVICE),
            "model": BETEL_LABEL, "model_id": BETEL_MODEL_ID, "ctx": BETEL_CTX},
        "muse_glimmer": {"ok": glimmer_health,
            "service": service_active(GLIMMER_SERVICE),
            "model": GLIMMER_LABEL, "model_id": GLIMMER_MODEL_ID, "ctx": GLIMMER_CTX},
        "qwensploit": {"ok": qwen_health,
            "service": service_active(QWEN_SERVICE),
            "model": QWEN_LABEL, "model_id": QWEN_MODEL_ID, "ctx": QWEN_CTX},
        "comfyui": {"ok": comfy_stats.is_some(),
            "version": comfy_stats.as_ref().and_then(|v| v.pointer("/system/comfyui_version")).cloned().unwrap_or(Value::Null),
            "queue_running": queue.as_ref().and_then(|q| q["queue_running"].as_array()).map(|a| a.len()).unwrap_or(0),
            "queue_pending": queue.as_ref().and_then(|q| q["queue_pending"].as_array()).map(|a| a.len()).unwrap_or(0)},
        "ollama": {"ok": ollama_ver.is_some(),
            "version": ollama_ver.as_ref().map(|v| v["version"].clone()).unwrap_or(Value::Null),
            "loaded": ps.as_ref().map(|v| v["models"].clone()).unwrap_or(json!([]))},
        "kali_mcp": {"ok": kali_health, "container": kali_container_running(),
            "container_name": "lu-kali", "api": "127.0.0.1:5000",
            "tools": KALI_TOOLS, "intrusive_tools": KALI_INTRUSIVE},
        "devops_mcp": lu_mcp_health(8643).await,
        "mikrotik_mcp": lu_mcp_health(8644).await,
        "lu_desktop": service_active("lu-desktop"),
        "gpu": gpu_info(),
        "lu_web_version": env!("CARGO_PKG_VERSION"),
    }))
    .into_response()
}

async fn models(State(app): State<Arc<App>>) -> Response {
    let tags = get_json(&app, &format!("{}/api/tags", app.ollama)).await;
    let ps = get_json(&app, &format!("{}/api/ps", app.ollama)).await;
    let loaded: Vec<String> = ps
        .as_ref()
        .and_then(|v| v["models"].as_array())
        .map(|a| a.iter().filter_map(|m| m["name"].as_str().map(String::from)).collect())
        .unwrap_or_default();
    let ollama: Vec<Value> = tags
        .as_ref()
        .and_then(|v| v["models"].as_array())
        .map(|a| {
            a.iter()
                // Derived Hermes variants are an implementation detail;
                // the picker shows the base model, LU maps it for Hermes.
                .filter(|m| !m["name"].as_str().unwrap_or("").starts_with("lu-hermes:"))
                .map(|m| {
                    json!({"name": m["name"], "size": m["size"],
                        "loaded": loaded.contains(&m["name"].as_str().unwrap_or("").to_string())})
                })
                .collect()
        })
        .unwrap_or_default();
    let mut comfy = serde_json::Map::new();
    for cat in ["diffusion_models", "checkpoints", "loras", "text_encoders", "vae", "clip_vision", "upscale_models"] {
        let mut files = Vec::new();
        if let Ok(rd) = std::fs::read_dir(app.models_dir.join(cat)) {
            for e in rd.flatten() {
                let name = e.file_name().to_string_lossy().to_string();
                if name.starts_with("put_") {
                    continue;
                }
                let size = e.metadata().map(|m| m.len()).unwrap_or(0);
                files.push(json!({"name": name, "size": size}));
            }
        }
        files.sort_by(|a, b| a["name"].as_str().cmp(&b["name"].as_str()));
        comfy.insert(cat.to_string(), json!(files));
    }
    let betel_loaded = betelgeuse_healthy(&app).await;
    let glimmer_loaded = glimmer_healthy(&app).await;
    let qwen_loaded = qwensploit_healthy(&app).await;
    Json(json!({"ollama": ollama, "comfy": comfy, "gpu": gpu_info(),
        "betelgeuse": [{"name": BETEL_MODEL_ID, "label": BETEL_LABEL,
                        "size": 32036540544u64, "loaded": betel_loaded}],
        "muse_glimmer": [{"name": GLIMMER_MODEL_ID, "label": GLIMMER_LABEL,
                        "size": GLIMMER_SIZE, "loaded": glimmer_loaded}],
        "qwensploit": [{"name": QWEN_MODEL_ID, "label": QWEN_LABEL,
                        "size": QWEN_SIZE, "loaded": qwen_loaded}]}))
    .into_response()
}

/// Free ComfyUI's VRAM cache when its queue is empty. Without this a 24B chat
/// model only gets part of the GPU (measured: dolphin 8.9/20.1 GB in VRAM,
/// 3.1 tok/s) because ComfyUI keeps the last diffusion model resident.
async fn auto_free_comfy(app: &App) {
    if let Ok(resp) = app.client.get(format!("{}/queue", app.comfy)).send().await {
        if let Ok(q) = resp.json::<Value>().await {
            let busy = q["queue_running"].as_array().map(|a| !a.is_empty()).unwrap_or(false)
                || q["queue_pending"].as_array().map(|a| !a.is_empty()).unwrap_or(false);
            if !busy {
                let _ = app
                    .client
                    .post(format!("{}/free", app.comfy))
                    .json(&json!({"unload_models": true, "free_memory": true}))
                    .send()
                    .await;
            }
        }
    }
}

/// Unload other Ollama models so the target gets the whole GPU. Two big
/// models cannot coexist in 20 GB; a partial CPU offload is ~6x slower.
async fn unload_other_models(app: &App, keep: &str) {
    if let Ok(resp) = app.client.get(format!("{}/api/ps", app.ollama)).send().await {
        if let Ok(ps) = resp.json::<Value>().await {
            if let Some(models) = ps["models"].as_array() {
                for m in models {
                    let name = m["name"].as_str().unwrap_or("");
                    if !name.is_empty() && name != keep {
                        let _ = app
                            .client
                            .post(format!("{}/api/generate", app.ollama))
                            .json(&json!({"model": name, "keep_alive": 0}))
                            .send()
                            .await;
                    }
                }
            }
        }
    }
}

/// llama.cpp-family backends (Betelgeuse fork + stock llama-server for
/// Muse Glimmer) share the same lifecycle: OpenAI-compatible API on
/// localhost, /health 503 while loading, no unload endpoint, so the
/// systemd service lifecycle is the VRAM mechanism. Only one of them
/// (or Ollama, or ComfyUI) holds the GPU at a time.
#[derive(Clone, Copy, PartialEq)]
enum LlamaKind {
    Betelgeuse,
    Glimmer,
    Qwensploit,
}

const LLAMA_KINDS: [LlamaKind; 3] =
    [LlamaKind::Betelgeuse, LlamaKind::Glimmer, LlamaKind::Qwensploit];

impl LlamaKind {
    fn name(self) -> &'static str {
        match self {
            LlamaKind::Betelgeuse => "betelgeuse",
            LlamaKind::Glimmer => "muse-glimmer",
            LlamaKind::Qwensploit => "qwensploit",
        }
    }
    fn service(self) -> &'static str {
        match self {
            LlamaKind::Betelgeuse => BETEL_SERVICE,
            LlamaKind::Glimmer => GLIMMER_SERVICE,
            LlamaKind::Qwensploit => QWEN_SERVICE,
        }
    }
    fn url(self, app: &App) -> &str {
        match self {
            LlamaKind::Betelgeuse => &app.betelgeuse,
            LlamaKind::Glimmer => &app.glimmer,
            LlamaKind::Qwensploit => &app.qwensploit,
        }
    }
    /// Stop every other llama backend (VRAM is mutually exclusive).
    fn stop_others(self) {
        for kind in LLAMA_KINDS {
            if kind != self {
                stop_llama(kind);
            }
        }
    }
    fn vision(self) -> bool {
        matches!(self, LlamaKind::Glimmer | LlamaKind::Qwensploit)
    }
}

async fn llama_healthy(app: &App, kind: LlamaKind) -> bool {
    // /health returns 503 with a JSON body while the model loads.
    match app.client.get(format!("{}/health", kind.url(app))).send().await {
        Ok(r) => r.status().is_success(),
        Err(_) => false,
    }
}

async fn betelgeuse_healthy(app: &App) -> bool {
    llama_healthy(app, LlamaKind::Betelgeuse).await
}

async fn glimmer_healthy(app: &App) -> bool {
    llama_healthy(app, LlamaKind::Glimmer).await
}

async fn qwensploit_healthy(app: &App) -> bool {
    llama_healthy(app, LlamaKind::Qwensploit).await
}

/// Start the backend service if needed and wait for the model to load.
/// First load reads tens of GB of GGUF from RAID, so allow minutes.
async fn ensure_llama(app: &App, kind: LlamaKind) -> Result<f64, String> {
    let t0 = std::time::Instant::now();
    if llama_healthy(app, kind).await {
        return Ok(0.0);
    }
    let st = std::process::Command::new("systemctl")
        .args(["start", kind.service()])
        .status();
    if !matches!(st, Ok(s) if s.success()) {
        return Err(format!("gagal start service {}", kind.service()));
    }
    for _ in 0..240 {
        tokio::time::sleep(std::time::Duration::from_secs(2)).await;
        if llama_healthy(app, kind).await {
            return Ok(t0.elapsed().as_secs_f64());
        }
        if !service_active(kind.service()) {
            return Err(format!(
                "service {} berhenti saat load — mungkin dihentikan request lain yang mengambil GPU (cek journalctl -u {})",
                kind.service(),
                kind.service()
            ));
        }
    }
    Err(format!("{} tidak ready dalam 480 detik", kind.name()))
}

/// These backends hold most of the VRAM while serving; stop before
/// Ollama chat, the other llama backend, or ComfyUI generate needs
/// the GPU. No unload endpoint exists, so the service lifecycle is
/// the unload mechanism.
fn stop_llama(kind: LlamaKind) {
    if service_active(kind.service()) {
        let _ = std::process::Command::new("systemctl")
            .args(["stop", kind.service()])
            .status();
    }
}

fn stop_llama_backends() {
    for kind in LLAMA_KINDS {
        stop_llama(kind);
    }
    // Hermes ctx-65536 variants (8194/8195/8196) hold most VRAM too.
    for svc in ["qwensploit-hermes", "betelgeuse-hermes", "muse-glimmer-hermes"] {
        if service_active(svc) {
            let _ = std::process::Command::new("systemctl")
                .args(["stop", svc]).status();
        }
    }
}

/// Validate vision attachments before they reach llama-server: only
/// data-URI images of whitelisted types, at most 2 per request, each
/// at most 8 MiB decoded. Remote URLs are rejected (no SSRF surface,
/// llama-server must never fetch arbitrary URLs on our behalf).
fn validate_glimmer_images(messages: &Value) -> Result<(), String> {
    const MAX_IMAGES: usize = 2;
    const MAX_IMAGE_BYTES: usize = 8 * 1024 * 1024;
    let mut count = 0usize;
    let Some(msgs) = messages.as_array() else {
        return Err("messages harus array".into());
    };
    if msgs.len() > 100 {
        return Err("terlalu banyak pesan dalam satu request".into());
    }
    for m in msgs {
        let Some(parts) = m["content"].as_array() else { continue };
        for part in parts {
            if part["type"].as_str() != Some("image_url") {
                continue;
            }
            count += 1;
            if count > MAX_IMAGES {
                return Err(format!("maksimal {MAX_IMAGES} gambar per request"));
            }
            let url = part.pointer("/image_url/url").and_then(|v| v.as_str()).unwrap_or("");
            let mut ok = false;
            for mime in ["image/png", "image/jpeg", "image/webp", "image/gif"] {
                if let Some(b64) = url.strip_prefix(&format!("data:{mime};base64,")) {
                    // Reject oversize before decoding (base64 inflates ~4/3).
                    if b64.len() > MAX_IMAGE_BYTES * 4 / 3 + 4 {
                        return Err("gambar terlalu besar (maks 8 MiB)".into());
                    }
                    match STANDARD.decode(b64.trim()) {
                        Ok(d) if !d.is_empty() && d.len() <= MAX_IMAGE_BYTES => {
                            // Magic bytes must match the claimed type.
                            let magic_ok = match mime {
                                "image/png" => d.starts_with(b"\x89PNG\r\n\x1a\n"),
                                "image/jpeg" => d.starts_with(b"\xff\xd8\xff"),
                                "image/gif" => d.starts_with(b"GIF8"),
                                "image/webp" => {
                                    d.len() > 12 && &d[0..4] == b"RIFF" && &d[8..12] == b"WEBP"
                                }
                                _ => false,
                            };
                            if !magic_ok {
                                return Err("isi gambar tidak cocok dengan tipe yang diklaim".into());
                            }
                            ok = true;
                        }
                        _ => return Err("data gambar base64 tidak valid / terlalu besar".into()),
                    }
                    break;
                }
            }
            if !ok {
                return Err("gambar harus data URI png/jpeg/webp/gif (URL eksternal ditolak)".into());
            }
        }
    }
    Ok(())
}

/// Chat via a llama.cpp-family OpenAI API, translated to the Ollama
/// NDJSON shape the frontend already renders ({message:{content}},
/// final eval_count/duration). Reasoning tokens are never forwarded:
/// only delta.content reaches the browser.
async fn chat_llama(app: Arc<App>, body: Value, kind: LlamaKind) -> Response {
    if kind.vision() {
        if let Err(e) = validate_glimmer_images(&body["messages"]) {
            return err(StatusCode::BAD_REQUEST, format!("{}: {e}", kind.name()));
        }
    }
    let auto_free = body.get("auto_free").and_then(|v| v.as_bool()).unwrap_or(true);
    if auto_free {
        auto_free_comfy(&app).await;
        unload_other_models(&app, "").await;
        kind.stop_others();
    }
    if let Err(e) = ensure_llama(&app, kind).await {
        return err(StatusCode::BAD_GATEWAY, format!("{}: {e}", kind.name()));
    }
    let temperature = body
        .pointer("/options/temperature")
        .and_then(|v| v.as_f64())
        .unwrap_or(0.7);
    let req = match kind {
        LlamaKind::Betelgeuse => json!({
            "model": "qwen4-35b-a3b-abliterated",
            "messages": body["messages"],
            "stream": true,
            "temperature": temperature,
            "stream_options": {"include_usage": true},
            // Thinking mode burns hundreds of tokens before any visible content
            // (measured: empty content at max_tokens 256); chat UI wants answers.
            "chat_template_kwargs": {"enable_thinking": false},
        }),
        LlamaKind::Glimmer | LlamaKind::Qwensploit => json!({
            "model": if kind == LlamaKind::Glimmer {
                "muse-glimmer-1.5-30b-uncensored"
            } else {
                "qwensploit-v2-27b-cybersecurity"
            },
            "messages": body["messages"],
            "stream": true,
            "temperature": temperature,
            "max_tokens": 4096,
            "stream_options": {"include_usage": true},
            // Both templates default to reasoning effort xhigh with no
            // reasoning-off mode; "low" is the minimum strength, so the
            // visible answer is not eaten by reasoning tokens.
            "reasoning_effort": "low",
            "chat_template_kwargs": {"reasoning_effort": "low"},
        }),
    };
    let client = reqwest::Client::builder().build().unwrap();
    let resp = match client
        .post(format!("{}/v1/chat/completions", kind.url(&app)))
        .json(&req)
        .send()
        .await
    {
        Ok(r) if r.status().is_success() => r,
        Ok(r) => {
            let status = r.status();
            let detail = r.text().await.unwrap_or_default();
            return err(
                StatusCode::BAD_GATEWAY,
                format!("{}: HTTP {status}: {}", kind.name(), truncate(&detail, 300)),
            );
        }
        Err(e) => return err(StatusCode::BAD_GATEWAY, format!("{}: {e}", kind.name())),
    };
    let (tx, rx) = tokio::sync::mpsc::channel::<Result<bytes::Bytes, std::io::Error>>(64);
    tokio::spawn(async move {
        let t0 = std::time::Instant::now();
        let mut stream = resp.bytes_stream();
        let mut buf = String::new();
        let mut eval_count: u64 = 0;
        while let Some(chunk) = stream.next().await {
            let Ok(chunk) = chunk else { break };
            buf.push_str(&String::from_utf8_lossy(&chunk));
            while let Some(pos) = buf.find('\n') {
                let line = buf[..pos].trim().to_string();
                buf.drain(..=pos);
                let Some(data) = line.strip_prefix("data:") else { continue };
                let data = data.trim();
                if data == "[DONE]" {
                    continue;
                }
                if let Ok(j) = serde_json::from_str::<Value>(data) {
                    if let Some(c) = j.pointer("/usage/completion_tokens").and_then(|v| v.as_u64()) {
                        eval_count = c;
                    }
                    let content = j
                        .pointer("/choices/0/delta/content")
                        .and_then(|v| v.as_str())
                        .unwrap_or("");
                    if !content.is_empty() {
                        let out = json!({"message": {"role": "assistant", "content": content},
                                         "done": false});
                        let _ = tx.send(Ok(bytes::Bytes::from(format!("{out}\n")))).await;
                    }
                }
            }
        }
        let done = json!({"message": {"role": "assistant", "content": ""}, "done": true,
                          "eval_count": eval_count,
                          "eval_duration": t0.elapsed().as_nanos() as u64});
        let _ = tx.send(Ok(bytes::Bytes::from(format!("{done}\n")))).await;
    });
    let stream = futures_util::stream::unfold(rx, |mut rx| async move {
        rx.recv().await.map(|item| (item, rx))
    });
    Response::builder()
        .header(header::CONTENT_TYPE, "application/x-ndjson")
        .body(Body::from_stream(stream))
        .unwrap()
}

async fn chat(State(app): State<Arc<App>>, Json(mut body): Json<Value>) -> Response {
    if body["model"].as_str() == Some(BETEL_MODEL_ID) {
        return chat_llama(app, body, LlamaKind::Betelgeuse).await;
    }
    if body["model"].as_str() == Some(GLIMMER_MODEL_ID) {
        return chat_llama(app, body, LlamaKind::Glimmer).await;
    }
    if body["model"].as_str() == Some(QWEN_MODEL_ID) {
        return chat_llama(app, body, LlamaKind::Qwensploit).await;
    }
    if body.get("auto_free").and_then(|v| v.as_bool()).unwrap_or(true) {
        stop_llama_backends();
    }
    if body.get("auto_free").and_then(|v| v.as_bool()).unwrap_or(true) {
        auto_free_comfy(&app).await;
        if let Some(model) = body["model"].as_str() {
            let model = model.to_string();
            unload_other_models(&app, &model).await;
        }
    }
    if let Some(obj) = body.as_object_mut() {
        obj.remove("auto_free");
        obj.entry("keep_alive").or_insert(json!("30m"));
        let opts = obj.entry("options").or_insert(json!({}));
        if let Some(o) = opts.as_object_mut() {
            o.entry("num_ctx").or_insert(json!(8192));
        }
    }
    // Stream Ollama NDJSON straight through to the browser.
    let client = reqwest::Client::builder().build().unwrap();
    match client.post(format!("{}/api/chat", app.ollama)).json(&body).send().await {
        Ok(resp) => {
            let stream = resp.bytes_stream().map(|r| {
                r.map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e.to_string()))
            });
            Response::builder()
                .header(header::CONTENT_TYPE, "application/x-ndjson")
                .body(Body::from_stream(stream))
                .unwrap()
        }
        Err(e) => err(StatusCode::BAD_GATEWAY, format!("ollama: {e}")),
    }
}

/// Warm a chat model into VRAM (model switcher "Load" button).
async fn load_model(State(app): State<Arc<App>>, Json(body): Json<Value>) -> Response {
    let model = body["model"].as_str().unwrap_or("").to_string();
    if model.is_empty() {
        return err(StatusCode::BAD_REQUEST, "model kosong");
    }
    let num_ctx = body["num_ctx"].as_u64().unwrap_or(8192);
    if model == BETEL_MODEL_ID || model == GLIMMER_MODEL_ID || model == QWEN_MODEL_ID {
        let kind = if model == BETEL_MODEL_ID {
            LlamaKind::Betelgeuse
        } else if model == GLIMMER_MODEL_ID {
            LlamaKind::Glimmer
        } else {
            LlamaKind::Qwensploit
        };
        if body.get("auto_free").and_then(|v| v.as_bool()).unwrap_or(true) {
            auto_free_comfy(&app).await;
            unload_other_models(&app, "").await;
            kind.stop_others();
        }
        return match ensure_llama(&app, kind).await {
            Ok(load_s) => Json(json!({"ok": true, "model": model, "load_s": load_s,
                "loaded": [{"name": model}]})).into_response(),
            Err(e) => err(StatusCode::BAD_GATEWAY, format!("{}: {e}", kind.name())),
        };
    }
    if body.get("auto_free").and_then(|v| v.as_bool()).unwrap_or(true) {
        stop_llama_backends();
        auto_free_comfy(&app).await;
        unload_other_models(&app, &model).await;
    }
    let t0 = std::time::Instant::now();
    let req = json!({"model": model, "prompt": "", "stream": false,
                     "keep_alive": "30m", "options": {"num_ctx": num_ctx}});
    let mut attempt = app.client.post(format!("{}/api/generate", app.ollama)).json(&req).send().await;
    if !matches!(&attempt, Ok(r) if r.status().is_success()) {
        // One retry after freeing everything (VRAM race with ComfyUI cache).
        auto_free_comfy(&app).await;
        unload_other_models(&app, &model).await;
        tokio::time::sleep(std::time::Duration::from_secs(2)).await;
        attempt = app.client.post(format!("{}/api/generate", app.ollama)).json(&req).send().await;
    }
    match attempt {
        Ok(resp) if resp.status().is_success() => {
            let ps = match app.client.get(format!("{}/api/ps", app.ollama)).send().await {
                Ok(r) => r.json::<Value>().await.ok(),
                Err(_) => None,
            };
            Json(json!({"ok": true, "model": model,
                        "load_s": t0.elapsed().as_secs_f64(),
                        "loaded": ps.as_ref().map(|v| v["models"].clone()).unwrap_or(json!([]))}))
                .into_response()
        }
        Ok(resp) => err(StatusCode::BAD_GATEWAY, format!("ollama load: {}", resp.status())),
        Err(e) => err(StatusCode::BAD_GATEWAY, format!("ollama: {e}")),
    }
}

#[derive(Deserialize)]
struct Upload {
    name: String,
    data_base64: String,
}

fn sanitize(name: &str) -> String {
    let base = FsPath::new(name)
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "upload.bin".into());
    base.chars()
        .map(|c| if c.is_ascii_alphanumeric() || "._-".contains(c) { c } else { '_' })
        .collect()
}

async fn upload(State(app): State<Arc<App>>, Json(u): Json<Upload>) -> Response {
    let data = match STANDARD.decode(u.data_base64.trim()) {
        Ok(d) if d.len() <= 200 * 1024 * 1024 => d,
        _ => return err(StatusCode::BAD_REQUEST, "base64 tidak valid / terlalu besar"),
    };
    let ts = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_millis();
    let fname = format!("luweb-{ts}-{}", sanitize(&u.name));
    if std::fs::write(app.input_dir.join(&fname), &data).is_err() {
        return err(StatusCode::INTERNAL_SERVER_ERROR, "gagal menulis file upload");
    }
    Json(json!({"filename": fname, "size": data.len()})).into_response()
}

async fn free_vram(State(app): State<Arc<App>>) -> Response {
    stop_llama_backends();
    let _ = app
        .client
        .post(format!("{}/free", app.comfy))
        .json(&json!({"unload_models": true, "free_memory": true}))
        .send()
        .await;
    Json(json!({"ok": true})).into_response()
}

async fn gallery(State(app): State<Arc<App>>) -> Response {
    let mut items: Vec<Value> = Vec::new();
    fn walk(dir: &FsPath, root: &FsPath, depth: u32, items: &mut Vec<Value>) {
        if depth > 3 {
            return;
        }
        if let Ok(rd) = std::fs::read_dir(dir) {
            for e in rd.flatten() {
                let p = e.path();
                if p.is_dir() {
                    walk(&p, root, depth + 1, items);
                } else {
                    let ext = p.extension().and_then(|s| s.to_str()).unwrap_or("").to_lowercase();
                    let kind = match ext.as_str() {
                        "png" | "jpg" | "jpeg" | "webp" | "gif" => "image",
                        "mp4" | "webm" | "mov" => "video",
                        "mp3" | "wav" | "flac" | "ogg" => "audio",
                        _ => continue,
                    };
                    let md = e.metadata().ok();
                    let mtime = md
                        .as_ref()
                        .and_then(|m| m.modified().ok())
                        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                        .map(|d| d.as_secs())
                        .unwrap_or(0);
                    let rel = p.strip_prefix(root).unwrap_or(&p).to_string_lossy().replace('\\', "/");
                    items.push(json!({"path": rel, "kind": kind, "mtime": mtime,
                        "size": md.map(|m| m.len()).unwrap_or(0)}));
                }
            }
        }
    }
    walk(&app.output_dir, &app.output_dir, 0, &mut items);
    items.sort_by(|a, b| b["mtime"].as_u64().cmp(&a["mtime"].as_u64()));
    items.truncate(80);
    Json(json!({"items": items})).into_response()
}

async fn media(
    State(app): State<Arc<App>>,
    Path(path): Path<String>,
    _q: Query<HashMap<String, String>>,
    _h: HeaderMap,
) -> Response {
    let root = match app.output_dir.canonicalize() {
        Ok(r) => r,
        Err(_) => return err(StatusCode::NOT_FOUND, "output dir tidak ada"),
    };
    let target = match root.join(&path).canonicalize() {
        Ok(t) if t.starts_with(&root) && t.is_file() => t,
        _ => return err(StatusCode::NOT_FOUND, "file tidak ditemukan"),
    };
    let ext = target.extension().and_then(|s| s.to_str()).unwrap_or("").to_lowercase();
    let ctype = match ext.as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        "gif" => "image/gif",
        "mp4" => "video/mp4",
        "webm" => "video/webm",
        "mov" => "video/quicktime",
        "mp3" => "audio/mpeg",
        "wav" => "audio/wav",
        "flac" => "audio/flac",
        "ogg" => "audio/ogg",
        _ => "application/octet-stream",
    };
    match tokio::fs::read(&target).await {
        Ok(bytes) => Response::builder()
            .header(header::CONTENT_TYPE, ctype)
            .header(header::CACHE_CONTROL, "private, max-age=3600")
            .body(Body::from(bytes))
            .unwrap(),
        Err(_) => err(StatusCode::NOT_FOUND, "gagal membaca file"),
    }
}

// ---------- ComfyUI graph builders ----------
fn s(v: &Value, k: &str, d: &str) -> String {
    v.get(k).and_then(|x| x.as_str()).unwrap_or(d).to_string()
}
fn i(v: &Value, k: &str, d: i64) -> i64 {
    v.get(k).and_then(|x| x.as_i64()).unwrap_or(d)
}
fn f(v: &Value, k: &str, d: f64) -> f64 {
    v.get(k).and_then(|x| x.as_f64()).unwrap_or(d)
}
fn seed_of(v: &Value) -> i64 {
    let sd = i(v, "seed", -1);
    if sd < 0 {
        (SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos() % 1_000_000_000) as i64
    } else {
        sd
    }
}

fn graph_image(req: &Value) -> Value {
    let model = s(req, "model", "flux");
    let prompt = s(req, "prompt", "");
    let w = i(req, "width", 1280);
    let h = i(req, "height", 720);
    let seed = seed_of(req);
    let count = i(req, "count", 1).clamp(1, 4);
    match model.as_str() {
        "zimage" | "character" => {
            let steps = i(req, "steps", 25);
            let mut g = json!({
                "1":{"class_type":"UNETLoader","inputs":{"unet_name":"z_image_bf16.safetensors","weight_dtype":"default"}},
                "2":{"class_type":"CLIPLoader","inputs":{"clip_name":"qwen_3_4b.safetensors","type":"lumina2","device":"default"}},
                "3":{"class_type":"VAELoader","inputs":{"vae_name":"ae.safetensors"}},
                "4":{"class_type":"CLIPTextEncode","inputs":{"text":prompt,"clip":["2",0]}},
                "5":{"class_type":"CLIPTextEncode","inputs":{"text":s(req,"negative",""),"clip":["2",0]}},
                "6":{"class_type":"EmptySD3LatentImage","inputs":{"width":w,"height":h,"batch_size":count}},
                "7":{"class_type":"ModelSamplingAuraFlow","inputs":{"model":["1",0],"shift":3.0}},
                "8":{"class_type":"KSampler","inputs":{"model":["7",0],"seed":seed,"steps":steps,"cfg":f(req,"cfg",4.0),
                    "sampler_name":"res_multistep","scheduler":"simple","positive":["4",0],"negative":["5",0],
                    "latent_image":["6",0],"denoise":1.0}},
                "9":{"class_type":"VAEDecode","inputs":{"samples":["8",0],"vae":["3",0]}},
                "10":{"class_type":"SaveImage","inputs":{"images":["9",0],"filename_prefix":"lu-web/zimage"}}
            });
            if model == "character" {
                g["11"] = json!({"class_type":"LoraLoader","inputs":{"model":["1",0],"clip":["2",0],
                    "lora_name":"char_alba_zimage.safetensors","strength_model":1.0,"strength_clip":1.0}});
                g["4"]["inputs"]["clip"] = json!(["11", 1]);
                g["5"]["inputs"]["clip"] = json!(["11", 1]);
                g["7"]["inputs"]["model"] = json!(["11", 0]);
                g["10"]["inputs"]["filename_prefix"] = json!("lu-web/character-alba");
            }
            g
        }
        "sdxl" => {
            let steps = i(req, "steps", 4);
            json!({
                "1":{"class_type":"CheckpointLoaderSimple","inputs":{"ckpt_name":"sd_xl_turbo_1.0_fp16.safetensors"}},
                "2":{"class_type":"CLIPTextEncode","inputs":{"text":prompt,"clip":["1",1]}},
                "3":{"class_type":"CLIPTextEncode","inputs":{"text":s(req,"negative","text, watermark"),"clip":["1",1]}},
                "4":{"class_type":"EmptyLatentImage","inputs":{"width":w,"height":h,"batch_size":count}},
                "5":{"class_type":"KSampler","inputs":{"model":["1",0],"seed":seed,"steps":steps,"cfg":1.0,
                    "sampler_name":"euler_ancestral","scheduler":"normal","positive":["2",0],"negative":["3",0],
                    "latent_image":["4",0],"denoise":1.0}},
                "6":{"class_type":"VAEDecode","inputs":{"samples":["5",0],"vae":["1",2]}},
                "7":{"class_type":"SaveImage","inputs":{"images":["6",0],"filename_prefix":"lu-web/sdxl-turbo"}}
            })
        }
        _ => {
            // FLUX.2 klein 4B distilled (proven graph)
            let steps = i(req, "steps", 4);
            json!({
                "1":{"class_type":"UNETLoader","inputs":{"unet_name":"flux-2-klein-4b.safetensors","weight_dtype":"default"}},
                "2":{"class_type":"CLIPLoader","inputs":{"clip_name":"qwen_3_4b.safetensors","type":"flux2","device":"default"}},
                "3":{"class_type":"VAELoader","inputs":{"vae_name":"flux2-vae.safetensors"}},
                "4":{"class_type":"CLIPTextEncode","inputs":{"text":prompt,"clip":["2",0]}},
                "5":{"class_type":"ConditioningZeroOut","inputs":{"conditioning":["4",0]}},
                "6":{"class_type":"EmptyFlux2LatentImage","inputs":{"width":w,"height":h,"batch_size":count}},
                "7":{"class_type":"RandomNoise","inputs":{"noise_seed":seed}},
                "8":{"class_type":"KSamplerSelect","inputs":{"sampler_name":"euler"}},
                "9":{"class_type":"Flux2Scheduler","inputs":{"steps":steps,"width":w,"height":h}},
                "10":{"class_type":"CFGGuider","inputs":{"model":["1",0],"positive":["4",0],"negative":["5",0],"cfg":1.0}},
                "11":{"class_type":"SamplerCustomAdvanced","inputs":{"noise":["7",0],"guider":["10",0],"sampler":["8",0],"sigmas":["9",0],"latent_image":["6",0]}},
                "12":{"class_type":"VAEDecode","inputs":{"samples":["11",0],"vae":["3",0]}},
                "13":{"class_type":"SaveImage","inputs":{"images":["12",0],"filename_prefix":"lu-web/flux2-klein"}}
            })
        }
    }
}

fn graph_animate_a14b(req: &Value, turbo: bool) -> Value {
    let (steps, cfg, split) = if turbo { (4, 1.0, 2) } else { (20, 3.5, 10) };
    let w = i(req, "width", 832);
    let h = i(req, "height", 480);
    let secs = f(req, "seconds", 5.0);
    let length = ((secs * 16.0).round() as i64).clamp(17, 161);
    let length = length - (length - 1) % 4; // 4n+1
    let seed = seed_of(req);
    let mut g = json!({
        "1":{"class_type":"UnetLoaderGGUF","inputs":{"unet_name":"Wan2.2-I2V-A14B-HighNoise-Q6_K.gguf"}},
        "2":{"class_type":"UnetLoaderGGUF","inputs":{"unet_name":"Wan2.2-I2V-A14B-LowNoise-Q6_K.gguf"}},
        "3":{"class_type":"ModelSamplingSD3","inputs":{"model":["1",0],"shift":5.0}},
        "4":{"class_type":"ModelSamplingSD3","inputs":{"model":["2",0],"shift":5.0}},
        "5":{"class_type":"CLIPLoader","inputs":{"clip_name":"umt5_xxl_fp8_e4m3fn_scaled.safetensors","type":"wan","device":"default"}},
        "6":{"class_type":"CLIPTextEncode","inputs":{"text":s(req,"prompt",""),"clip":["5",0]}},
        "7":{"class_type":"CLIPTextEncode","inputs":{"text":WAN_NEG,"clip":["5",0]}},
        "8":{"class_type":"VAELoader","inputs":{"vae_name":"wan_2.1_vae.safetensors"}},
        "9":{"class_type":"LoadImage","inputs":{"image":s(req,"image","")}},
        "10":{"class_type":"WanImageToVideo","inputs":{"positive":["6",0],"negative":["7",0],"vae":["8",0],
            "width":w,"height":h,"length":length,"batch_size":1,"start_image":["9",0]}},
        "11":{"class_type":"KSamplerAdvanced","inputs":{"model":["3",0],"add_noise":"enable","noise_seed":seed,
            "steps":steps,"cfg":cfg,"sampler_name":"euler","scheduler":"simple","positive":["10",0],
            "negative":["10",1],"latent_image":["10",2],"start_at_step":0,"end_at_step":split,
            "return_with_leftover_noise":"enable"}},
        "12":{"class_type":"KSamplerAdvanced","inputs":{"model":["4",0],"add_noise":"disable","noise_seed":0,
            "steps":steps,"cfg":cfg,"sampler_name":"euler","scheduler":"simple","positive":["10",0],
            "negative":["10",1],"latent_image":["11",0],"start_at_step":split,"end_at_step":10000,
            "return_with_leftover_noise":"disable"}},
        "13":{"class_type":"VAEDecode","inputs":{"samples":["12",0],"vae":["8",0]}},
        "14":{"class_type":"CreateVideo","inputs":{"images":["13",0],"fps":16.0}},
        "15":{"class_type":"SaveVideo","inputs":{"video":["14",0],
            "filename_prefix": if turbo {"lu-web/wan22-i2v-turbo"} else {"lu-web/wan22-i2v-quality"},
            "format":"auto","codec":"auto"}}
    });
    if turbo {
        g["16"] = json!({"class_type":"LoraLoaderModelOnly","inputs":{"model":["1",0],
            "lora_name":"wan2.2_i2v_lightx2v_4steps_lora_v1_high_noise.safetensors","strength_model":1.0}});
        g["17"] = json!({"class_type":"LoraLoaderModelOnly","inputs":{"model":["2",0],
            "lora_name":"wan2.2_i2v_lightx2v_4steps_lora_v1_low_noise.safetensors","strength_model":1.0}});
        g["3"]["inputs"]["model"] = json!(["16", 0]);
        g["4"]["inputs"]["model"] = json!(["17", 0]);
    }
    g
}

fn graph_wan5b(req: &Value, with_image: bool) -> Value {
    let w = i(req, "width", 1280);
    let h = i(req, "height", 704);
    let secs = f(req, "seconds", 5.0);
    let length = ((secs * 24.0).round() as i64).clamp(25, 241);
    let length = length - (length - 1) % 4;
    let seed = seed_of(req);
    let mut g = json!({
        "1":{"class_type":"UNETLoader","inputs":{"unet_name":"wan2.2_ti2v_5B_fp16.safetensors","weight_dtype":"default"}},
        "2":{"class_type":"CLIPLoader","inputs":{"clip_name":"umt5_xxl_fp8_e4m3fn_scaled.safetensors","type":"wan","device":"default"}},
        "3":{"class_type":"VAELoader","inputs":{"vae_name":"wan2.2_vae.safetensors"}},
        "4":{"class_type":"CLIPTextEncode","inputs":{"text":s(req,"prompt",""),"clip":["2",0]}},
        "5":{"class_type":"CLIPTextEncode","inputs":{"text":WAN_NEG,"clip":["2",0]}},
        "6":{"class_type":"ModelSamplingSD3","inputs":{"model":["1",0],"shift":8.0}},
        "7":{"class_type":"Wan22ImageToVideoLatent","inputs":{"vae":["3",0],"width":w,"height":h,"length":length,"batch_size":1}},
        "8":{"class_type":"KSampler","inputs":{"model":["6",0],"seed":seed,"steps":i(req,"steps",20),"cfg":5.0,
            "sampler_name":"uni_pc","scheduler":"simple","positive":["4",0],"negative":["5",0],
            "latent_image":["7",0],"denoise":1.0}},
        "9":{"class_type":"VAEDecode","inputs":{"samples":["8",0],"vae":["3",0]}},
        "10":{"class_type":"CreateVideo","inputs":{"images":["9",0],"fps":24.0}},
        "11":{"class_type":"SaveVideo","inputs":{"video":["10",0],
            "filename_prefix": if with_image {"lu-web/wan5b-animate"} else {"lu-web/wan5b-t2v"},
            "format":"auto","codec":"auto"}}
    });
    if with_image {
        g["12"] = json!({"class_type":"LoadImage","inputs":{"image":s(req,"image","")}});
        g["7"]["inputs"]["start_image"] = json!(["12", 0]);
    }
    g
}

fn graph_music(req: &Value) -> Value {
    let secs = f(req, "seconds", 60.0).clamp(10.0, 240.0);
    let seed = seed_of(req);
    json!({
        "1":{"class_type":"CheckpointLoaderSimple","inputs":{"ckpt_name":"ace_step_1.5_turbo_aio.safetensors"}},
        "2":{"class_type":"TextEncodeAceStepAudio1.5","inputs":{"clip":["1",1],
            "tags":s(req,"prompt",""),"lyrics":s(req,"lyrics",""),"seed":seed,
            "bpm":i(req,"bpm",120),"duration":secs,"timesignature":"4","language":s(req,"language","en"),
            "keyscale":"C major","generate_audio_codes":true,"cfg_scale":2.0,"temperature":0.85,
            "top_p":0.9,"top_k":0,"min_p":0.0}},
        "3":{"class_type":"ConditioningZeroOut","inputs":{"conditioning":["2",0]}},
        "4":{"class_type":"ModelSamplingAuraFlow","inputs":{"model":["1",0],"shift":3.0}},
        "5":{"class_type":"EmptyAceStep1.5LatentAudio","inputs":{"seconds":secs,"batch_size":1}},
        "6":{"class_type":"KSampler","inputs":{"model":["4",0],"seed":seed,"steps":8,"cfg":1.0,
            "sampler_name":"euler","scheduler":"simple","positive":["2",0],"negative":["3",0],
            "latent_image":["5",0],"denoise":1.0}},
        "7":{"class_type":"VAEDecodeAudio","inputs":{"samples":["6",0],"vae":["1",2]}},
        "8":{"class_type":"SaveAudioMP3","inputs":{"audio":["7",0],"filename_prefix":"lu-web/music","quality":"V0"}}
    })
}

fn graph_lipsync(req: &Value) -> Value {
    let w = i(req, "width", 640);
    let h = i(req, "height", 640);
    let seed = seed_of(req);
    json!({
        "1":{"class_type":"UnetLoaderGGUF","inputs":{"unet_name":"Wan2.2-S2V-14B-Q4_K_M.gguf"}},
        "2":{"class_type":"CLIPLoader","inputs":{"clip_name":"umt5_xxl_fp8_e4m3fn_scaled.safetensors","type":"wan","device":"default"}},
        "3":{"class_type":"VAELoader","inputs":{"vae_name":"wan_2.1_vae.safetensors"}},
        "4":{"class_type":"CLIPTextEncode","inputs":{"text":s(req,"prompt","The person speaks naturally to the camera, expressive facial movement."),"clip":["2",0]}},
        "5":{"class_type":"CLIPTextEncode","inputs":{"text":WAN_NEG,"clip":["2",0]}},
        "6":{"class_type":"LoadImage","inputs":{"image":s(req,"image","")}},
        "7":{"class_type":"LoadAudio","inputs":{"audio":s(req,"audio","")}},
        "8":{"class_type":"AudioEncoderLoader","inputs":{"audio_encoder_name":"wav2vec2_large_english_fp16.safetensors"}},
        "9":{"class_type":"AudioEncoderEncode","inputs":{"audio_encoder":["8",0],"audio":["7",0]}},
        "10":{"class_type":"WanSoundImageToVideo","inputs":{"positive":["4",0],"negative":["5",0],"vae":["3",0],
            "width":w,"height":h,"length":77,"batch_size":1,
            "audio_encoder_output":["9",0],"ref_image":["6",0]}},
        "11":{"class_type":"ModelSamplingSD3","inputs":{"model":["1",0],"shift":8.0}},
        "12":{"class_type":"KSampler","inputs":{"model":["11",0],"seed":seed,"steps":20,"cfg":6.0,
            "sampler_name":"uni_pc","scheduler":"simple","positive":["10",0],"negative":["10",1],
            "latent_image":["10",2],"denoise":1.0}},
        "13":{"class_type":"VAEDecode","inputs":{"samples":["12",0],"vae":["3",0]}},
        "14":{"class_type":"CreateVideo","inputs":{"images":["13",0],"fps":16.0,"audio":["7",0]}},
        "15":{"class_type":"SaveVideo","inputs":{"video":["14",0],"filename_prefix":"lu-web/lipsync",
            "format":"auto","codec":"auto"}}
    })
}

async fn generate(State(app): State<Arc<App>>, Json(req): Json<Value>) -> Response {
    let lane = s(&req, "lane", "");
    let graph = match lane.as_str() {
        "image" | "character" => graph_image(&req),
        "animate" => match s(&req, "engine", "a14b-turbo").as_str() {
            "a14b-quality" => graph_animate_a14b(&req, false),
            "wan5b" => graph_wan5b(&req, true),
            _ => graph_animate_a14b(&req, true),
        },
        "t2v" => graph_wan5b(&req, false),
        "music" => graph_music(&req),
        "lipsync" => graph_lipsync(&req),
        _ => return err(StatusCode::BAD_REQUEST, format!("lane tidak dikenal: {lane}")),
    };
    if (lane == "animate" || lane == "lipsync") && s(&req, "image", "").is_empty() {
        return err(StatusCode::BAD_REQUEST, "gambar wajib diupload dulu");
    }
    if lane == "lipsync" && s(&req, "audio", "").is_empty() {
        return err(StatusCode::BAD_REQUEST, "audio wajib diupload dulu");
    }
    let queue = get_json(&app, &format!("{}/queue", app.comfy)).await;
    let pending = queue
        .as_ref()
        .map(|q| {
            q["queue_running"].as_array().map(|a| a.len()).unwrap_or(0)
                + q["queue_pending"].as_array().map(|a| a.len()).unwrap_or(0)
        })
        .unwrap_or(0);
    if pending == 0 {
        // Generate gets the GPU: the llama backends would otherwise
        // hold VRAM ComfyUI needs (they restart on next chat).
        stop_llama_backends();
        unload_other_models(&app, "").await;
    }
    let resp = app
        .client
        .post(format!("{}/prompt", app.comfy))
        .json(&json!({"prompt": graph, "client_id": "lu-web"}))
        .send()
        .await;
    match resp {
        Ok(r) => {
            let status = r.status();
            let body: Value = r.json().await.unwrap_or(json!({}));
            if status.is_success() {
                Json(json!({"prompt_id": body["prompt_id"], "queue_ahead": pending})).into_response()
            } else {
                err(StatusCode::BAD_GATEWAY, format!("comfyui menolak graph: {body}"))
            }
        }
        Err(e) => err(StatusCode::BAD_GATEWAY, format!("comfyui: {e}")),
    }
}

async fn job(State(app): State<Arc<App>>, Path(id): Path<String>) -> Response {
    if let Some(hist) = get_json(&app, &format!("{}/history/{id}", app.comfy)).await {
        if let Some(entry) = hist.get(&id) {
            let msgs = entry.pointer("/status/messages").and_then(|m| m.as_array()).cloned().unwrap_or_default();
            let failed = msgs.iter().any(|m| m[0] == "execution_error");
            let mut files = Vec::new();
            if let Some(outputs) = entry["outputs"].as_object() {
                for (_, out) in outputs {
                    for key in ["images", "audio", "gifs", "videos"] {
                        if let Some(arr) = out[key].as_array() {
                            for f in arr {
                                let sub = f["subfolder"].as_str().unwrap_or("");
                                let name = f["filename"].as_str().unwrap_or("");
                                let path = if sub.is_empty() { name.to_string() } else { format!("{sub}/{name}") };
                                files.push(json!({"path": path, "filename": name}));
                            }
                        }
                    }
                }
            }
            return Json(json!({"state": if failed {"error"} else {"done"}, "files": files,
                "detail": if failed { json!(msgs) } else { Value::Null }})).into_response();
        }
    }
    let queue = get_json(&app, &format!("{}/queue", app.comfy)).await;
    let mut state = "unknown";
    if let Some(q) = &queue {
        for (key, st) in [("queue_running", "running"), ("queue_pending", "pending")] {
            if let Some(arr) = q[key].as_array() {
                if arr.iter().any(|item| item[1].as_str() == Some(id.as_str())) {
                    state = st;
                }
            }
        }
    }
    Json(json!({"state": state, "files": []})).into_response()
}

// ================= Agent mode (autonomous, Hermes-style) =================
// Server-side agent loop: model -> tool call -> tool result -> repeat.
// Safety: approval gate for exec/write (auto-approve opt-in, default off),
// hard blocklist, workspace-confined writes, append-only audit log.

struct AgentRun {
    inner: Mutex<AgentInner>,
    approval: Mutex<Option<tokio::sync::oneshot::Sender<bool>>>,
    stop: AtomicBool,
    child_pid: Mutex<Option<u32>>,
    hermes: Mutex<Option<HermesState>>,
}
struct HermesState {
    run_id: String,
    pending: Option<(String, i64)>, // (prompt_id, execution_generation)
}
struct AgentInner {
    id: String,
    task: String,
    model: String,
    auto_approve: bool,
    max_steps: u64,
    status: String, // running | waiting_approval | done | error | stopped
    events: Vec<Value>,
    final_answer: String,
    created: u64,
    steps: u64,
    engine: String, // native | hermes
    use_kali_mcp: bool,
    use_devops_mcp: bool,
    use_mikrotik_mcp: bool,
}

fn now_s() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs()
}
fn truncate(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_string()
    } else {
        let t: String = s.chars().take(max).collect();
        format!("{t}\n…[truncated, {} chars total]", s.chars().count())
    }
}

/// Head+tail truncation for tool results entering agent messages:
/// keeps the opening lines and the closing summary/error lines.
fn truncate_head_tail(s: &str, max: usize) -> String {
    let total = s.chars().count();
    if total <= max {
        return s.to_string();
    }
    let head_n = max * 3 / 4;
    let tail_n = max - head_n;
    let head: String = s.chars().take(head_n).collect();
    let tail: String = s.chars().skip(total - tail_n).collect();
    format!("{head}\n…[truncated middle, {total} chars total]…\n{tail}")
}

// ---- Agent context management -------------------------------------------
// A real Qwensploit agent session died 2026-12-20 at step 19 with
// "request (16397 tokens) exceeds the available context size (16384)":
// tool results (kali_tools schemas, nikto/nmap output, SPA HTML) stacked
// up with no budget check. Fix: per-model ctx budget, token estimate
// before every call, reserved output tokens, automatic compaction of
// old tool results into short summaries, and aggressive-compaction
// retry (max 2) if the backend still reports exceed_context_size.

/// (ctx tokens, reserved output tokens) for an agent model.
fn agent_ctx_budget(model: &str) -> (usize, usize) {
    if model == BETEL_MODEL_ID {
        (BETEL_CTX, 4096)
    } else if model == GLIMMER_MODEL_ID {
        (GLIMMER_CTX, 1536)
    } else if model == QWEN_MODEL_ID {
        (QWEN_CTX, 4096)
    } else {
        (OLLAMA_AGENT_CTX, 2048)
    }
}

/// Conservative token estimate: ~3 chars/token (ID text + code + JSON
/// tokenize denser than English prose) + per-message overhead.
fn est_tokens_str(s: &str) -> usize {
    s.chars().count() / 3 + 1
}
#[derive(Clone, Copy)]
struct McpModes { kali: bool, devops: bool, mikrotik: bool }
impl McpModes { fn label(&self) -> String {
    let mut on = vec![];
    if self.kali { on.push("🛡 Kali"); }
    if self.devops { on.push("🛠 DevOps"); }
    if self.mikrotik { on.push("📡 MikroTik"); }
    if on.is_empty() { "⚡ Agent langsung (tanpa MCP)".into() }
    else { format!("MCP: {}", on.join(" + ")) }
}}
fn est_tokens_messages(messages: &[Value], modes: McpModes) -> usize {
    let mut total = est_tokens_str(&tool_schemas(modes).to_string());
    for m in messages {
        total += 8;
        if let Some(c) = m["content"].as_str() {
            total += est_tokens_str(c);
        } else if !m["content"].is_null() {
            total += est_tokens_str(&m["content"].to_string());
        }
        if let Some(tc) = m.get("tool_calls") {
            total += est_tokens_str(&tc.to_string());
        }
        if let Some(n) = m.get("name").or_else(|| m.get("tool_name")) {
            total += est_tokens_str(&n.to_string());
        }
    }
    total
}

/// One-line-ish summary of a message being compacted away: tool name,
/// core args, and key result lines (open ports, errors, HTTP status…).
fn summarize_message(m: &Value, cap: usize) -> String {
    let role = m["role"].as_str().unwrap_or("?");
    let mut parts: Vec<String> = Vec::new();
    if let Some(calls) = m["tool_calls"].as_array() {
        for tc in calls {
            let name = tc.pointer("/function/name").and_then(|v| v.as_str())
                .unwrap_or("tool");
            let args = tc.pointer("/function/arguments")
                .map(|v| if let Some(s) = v.as_str() { s.to_string() } else { v.to_string() })
                .unwrap_or_default();
            parts.push(format!("call {name} {}", truncate(&args, 180)));
        }
    }
    let content = m["content"].as_str().unwrap_or("");
    if !content.trim().is_empty() {
        let tool = m.get("name").or_else(|| m.get("tool_name"))
            .and_then(|v| v.as_str()).unwrap_or(role);
        let keys = ["open", "error", "ERROR", "HTTP", "exit_code", "wrote",
            "healthy", "BLOCKED", "REJECTED", "vuln", "CVE-", "200", "401",
            "403", "404", "timed out", "not in allowlist"];
        let mut picked: Vec<String> = Vec::new();
        for line in content.lines() {
            let l = line.trim();
            if l.is_empty() { continue; }
            if picked.len() < 2 || keys.iter().any(|k| l.contains(k)) {
                picked.push(truncate(l, 160));
            }
            if picked.len() >= 6 { break; }
        }
        parts.push(format!("{tool}: {}", picked.join(" | ")));
    }
    truncate(&parts.join(" ; "), cap)
}

/// Compact `messages` in place if the estimate exceeds the prompt
/// budget (ctx - reserve - margin). Keeps system + task + the last
/// few messages intact; older turns become one summary user message.
/// Returns Some((before_est, after_est)) when compaction happened.
fn compact_messages(messages: &mut Vec<Value>, ctx: usize, reserve: usize,
                    aggressive: bool, modes: McpModes) -> Option<(usize, usize)> {
    let budget = ctx.saturating_sub(reserve + 256);
    let before = est_tokens_messages(messages, modes);
    if before <= budget && !aggressive {
        return None;
    }
    if messages.len() <= 3 {
        return None;
    }
    // Try progressively harder: fewer intact tail messages, shorter
    // per-message summaries, capped tail tool results.
    for (keep_tail, cap, tail_cap) in
        [(6usize, 320usize, 4000usize), (4, 200, 2000), (2, 120, 1000), (2, 80, 500)]
    {
        if aggressive && keep_tail > 2 { continue; }
        let mut cut = messages.len().saturating_sub(keep_tail).max(2);
        // Never start the intact tail with an orphan tool message.
        while cut > 2 && messages[cut]["role"].as_str() == Some("tool") {
            cut -= 1;
        }
        if cut <= 2 && keep_tail > 2 { continue; }
        let summary_lines: Vec<String> = messages[2..cut].iter()
            .map(|m| format!("- {}", summarize_message(m, cap)))
            .filter(|l| l.len() > 3).collect();
        let mut rebuilt: Vec<Value> = vec![messages[0].clone(), messages[1].clone()];
        if !summary_lines.is_empty() {
            rebuilt.push(json!({"role": "user", "content": format!(
                "[CONTEXT COMPACTED by LU Web to fit ctx {ctx}: earlier steps summarized below; \
                 full results remain in the session trace/audit. Do not repeat finished steps.]\n{}",
                summary_lines.join("\n"))}));
        }
        for m in &messages[cut..] {
            let mut m = m.clone();
            if m["role"].as_str() == Some("tool") {
                if let Some(c) = m["content"].as_str() {
                    m["content"] = json!(truncate_head_tail(c, tail_cap));
                }
            }
            rebuilt.push(m);
        }
        let after = est_tokens_messages(&rebuilt, modes);
        if after <= budget || keep_tail == 2 && cap == 80 {
            *messages = rebuilt;
            return Some((before, after));
        }
    }
    None
}

const AGENT_TOOLS: &[&str] = &[
    "exec", "read_file", "write_file", "list_dir", "http_fetch", "web_search",
    "generate_image", "system_info", "memory_read", "memory_write",
    "memory_search", "brain_read", "brain_write",
    "skill_list", "skill_read", "skill_write", "kali_mcp", "kali_tools",
    "devops_mcp", "devops_tools", "mikrotik_mcp", "mikrotik_tools",
];

/// Kali MCP (Wh0am123/MCP-Kali-Server, Kali package mcp-kali-server) runs
/// in the lu-kali container; its API has NO auth and is published only on
/// 127.0.0.1:5000. LU Web is the MCP client (stdio bridge via docker exec)
/// and the only gateway. Read-only scans follow auto-approve; intrusive
/// tools always need human approval, even with auto-approve ON.
const KALI_TOOLS: &[&str] = &[
    "nmap_scan", "gobuster_scan", "dirb_scan", "nikto_scan", "sqlmap_scan",
    "metasploit_run", "hydra_attack", "john_crack", "wpscan_analyze",
    "enum4linux_scan", "server_health", "execute_command",
];
const KALI_INTRUSIVE: &[&str] = &[
    "sqlmap_scan", "hydra_attack", "john_crack", "metasploit_run",
    "execute_command",
];
const DEVOPS_TOOLS: &[&str] = &["docker_list","docker_inspect","docker_logs","docker_stats",
    "docker_images","docker_networks","docker_volumes","service_status","service_journal",
    "listening_ports","disk_usage","http_check","dns_check","ssl_check","ssl_local_certs",
    "webserver_status","webserver_error_log","docker_restart","docker_start","docker_stop",
    "service_restart","service_reload","webserver_reload"];
const DEVOPS_WRITE: &[&str] = &["docker_restart","docker_start","docker_stop",
    "service_restart","service_reload","webserver_reload"];
const MIKROTIK_TOOLS: &[&str] = &["device_list","system_resource","interfaces","ip_addresses",
    "routes","bgp_sessions","firewall_filter","firewall_nat","dhcp_leases","neighbors",
    "router_logs","ping_from_router","wireless_registrations","queues",
    "interface_set_disabled","firewall_rule_set_disabled","address_list_add","address_list_remove"];
const MIKROTIK_WRITE: &[&str] = &["interface_set_disabled","firewall_rule_set_disabled",
    "address_list_add","address_list_remove"];
const DEVOPS_TOOLS_SUMMARY: &str = "DevOps MCP tools (23). Call devops_mcp {tool, arguments}. Read (auto): docker_list{all}, docker_inspect{container*} (env redacted), docker_logs{container*,tail<=500}, docker_stats, docker_images, docker_networks, docker_volumes, service_status{service*}, service_journal{service*,tail}, listening_ports, disk_usage, http_check{url*}, dns_check{host*}, ssl_check{host*,port[443],server_name}, ssl_local_certs, webserver_status, webserver_error_log{tail}. Write (ALWAYS approval): docker_restart/start/stop{container*}, service_restart/reload{service*} (critical refused), webserver_reload (nginx -t first). No shell/delete/prune.";
const MIKROTIK_TOOLS_SUMMARY: &str = "MikroTik MCP tools (18). Call mikrotik_mcp {tool, arguments{device*,...}}. Read (auto): device_list, system_resource, interfaces, ip_addresses, routes, bgp_sessions, firewall_filter, firewall_nat, dhcp_leases, neighbors, router_logs{tail}, ping_from_router{address*,count<=10}, wireless_registrations, queues. Write (ALWAYS approval): interface_set_disabled{interface*,disabled*}, firewall_rule_set_disabled{table* filter|nat,id*,disabled*}, address_list_add{list*,address*,comment}, address_list_remove{list*,address*}. Devices configured in panel MikroTik; credentials never returned.";
fn lu_mcp_token() -> String {
    std::fs::read_to_string("/opt/lu-mcp/token.txt").unwrap_or_default().trim().to_string()
}
async fn lu_mcp_health(port: u16) -> Value {
    let client = reqwest::Client::builder().timeout(std::time::Duration::from_secs(3)).build().unwrap();
    match client.get(format!("http://127.0.0.1:{port}/health")).send().await {
        Ok(r) => r.json().await.unwrap_or(json!({"ok": false})),
        Err(_) => json!({"ok": false}),
    }
}
async fn lu_mcp_call(app: &App, port: u16, tool: &str, arguments: Value) -> String {
    let resp = app.client.post(format!("http://127.0.0.1:{port}/mcp"))
        .bearer_auth(lu_mcp_token())
        .json(&json!({"jsonrpc":"2.0","id":1,"method":"tools/call",
            "params":{"name":tool,"arguments":arguments}}))
        .send().await;
    match resp {
        Ok(r) => {
            let v: Value = r.json().await.unwrap_or(json!({}));
            v.pointer("/result/content/0/text").and_then(|t| t.as_str())
                .map(|t| truncate(t, 12000))
                .unwrap_or_else(|| format!("ERROR MCP {port}: {}", truncate(&v.to_string(), 500)))
        }
        Err(e) => format!("ERROR MCP 127.0.0.1:{port} tidak terjangkau: {e}"),
    }
}

/// Compact kali_tools answer (<2500 chars). The full MCP tools/list
/// schema was ~12k chars (~3k tokens) injected into agent context on
/// every session — a direct contributor to the ctx-overflow death.
/// Full schemas stay server-side (validated in normalize_kali_args);
/// this lists each tool with required + core optional arguments.
const KALI_TOOLS_SUMMARY: &str = "\
Kali MCP tools (12). Call kali_mcp {tool, arguments}. Defaults in [].\n\
Read-only (auto-approve):\n\
- server_health {} — always first.\n\
- nmap_scan {target*, scan_type[-sV], ports, additional_args} scan_type is an nmap FLAG: -sV service/version, -sT tcp connect, -sU udp, -sn ping/host discovery. e.g. {\"target\":\"127.0.0.1\",\"scan_type\":\"-sV\",\"ports\":\"5000\"}. Avoid additional_args --script=vuln (very slow, times out).\n\
- gobuster_scan {url*, mode[dir], wordlist[/usr/share/wordlists/dirb/common.txt], additional_args}\n\
- dirb_scan {url*, wordlist[dirb/common.txt], additional_args}\n\
- nikto_scan {target*, additional_args} target may be URL.\n\
- wpscan_analyze {url*, additional_args} (no API token configured)\n\
- enum4linux_scan {target*, additional_args[-a]}\n\
Intrusive (ALWAYS human approval):\n\
- sqlmap_scan {url*, data, additional_args}\n\
- hydra_attack {target*, service*, username, username_file, password, password_file, additional_args}\n\
- john_crack {hash_file*, wordlist[rockyou.txt], format_type, additional_args} hash_file under /work.\n\
- metasploit_run {module*, options{}} (no PostgreSQL DB)\n\
- execute_command {command*} shell inside lu-kali container only.\n\
Work dir /work in container = agent-workspace/kali-work on host. \
Save big output there, report a summary.";

/// Validate + normalize kali_mcp arguments before upstream so model
/// mistakes (e.g. nmap scan_type "service") are fixed or rejected
/// locally with a correction message, never sent upstream to fail.
fn normalize_kali_args(tool: &str, args: &Value) -> Result<Value, String> {
    let mut a = args.clone();
    let obj = a.as_object_mut()
        .ok_or_else(|| "ERROR: kali_mcp arguments must be an object".to_string())?;
    if tool == "nmap_scan" {
        let raw = obj.get("scan_type").and_then(|v| v.as_str())
            .unwrap_or("").trim().to_string();
        let norm = match raw.to_lowercase().as_str() {
            "" | "-sv" | "service" | "version" | "service-version"
            | "services" | "sv" => "-sV",
            "-st" | "tcp" | "connect" | "tcp-connect" => "-sT",
            "-su" | "udp" => "-sU",
            "-sn" | "ping" | "host" | "host-discovery" | "discovery" => "-sn",
            "-ss" | "syn" => "-sS",
            "-sa" => "-sA",
            "-o" | "os" => "-O",
            other => return Err(format!(
                "ERROR: nmap_scan scan_type '{other}' tidak dikenal. scan_type harus flag nmap: \
                 -sV (service/version), -sT (tcp), -sU (udp), -sn (ping/host). \
                 Perbaiki argumen lalu panggil lagi; upstream tidak dipanggil.")),
        };
        obj.insert("scan_type".into(), json!(norm));
    }
    Ok(a)
}

fn kali_container_running() -> bool {
    std::process::Command::new("docker")
        .args(["inspect", "-f", "{{.State.Running}}", "lu-kali"])
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim() == "true")
        .unwrap_or(false)
}

async fn kali_healthy() -> bool {
    let client = match reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(3)).build() {
        Ok(c) => c,
        Err(_) => return false,
    };
    for path in ["/health", "/"] {
        if let Ok(r) = client.get(format!("http://127.0.0.1:5000{path}")).send().await {
            if r.status().is_success() {
                return true;
            }
        }
    }
    false
}

fn agent_skill_names(app: &App) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(app.agent_workspace.join("agent-skills"))
        .map(|rd| rd.flatten().filter_map(|e| e.file_name().into_string().ok())
            .filter(|n| n.ends_with(".md"))
            .map(|n| n.trim_end_matches(".md").to_string()).collect())
        .unwrap_or_default();
    names.sort();
    names
}
// ---- Agent brain (persistent memory / soul / tools) --------------------
// Brain files live in the agent workspace and are loaded into every run's
// system prompt (capped per backend ctx): SOUL.md (identity/persona),
// AGENTS.md (operating manual), USER.md (operator profile), TOOLS.md
// (local environment notes), MEMORY.md (curated long-term memory),
// IDENTITY.md, and memory/YYYY-MM-DD.md daily logs. Seeds ship in
// agent-brain-seed/ and are written ONLY when missing — redeploys never
// overwrite user/agent edits. Legacy memory.md is migrated into
// MEMORY.md once and kept on disk. SOUL/AGENTS/IDENTITY writes always
// need human approval; secret-looking content is rejected outright.

const BRAIN_FILES: &[&str] = &[
    "SOUL.md", "AGENTS.md", "USER.md", "TOOLS.md", "MEMORY.md", "IDENTITY.md",
];
const BRAIN_PROTECTED: &[&str] = &["SOUL.md", "AGENTS.md", "IDENTITY.md"];
const BRAIN_MAX_CONTENT: usize = 128 * 1024;

fn brain_seed(name: &str) -> Option<&'static str> {
    Some(match name {
        "SOUL.md" => include_str!("../agent-brain-seed/SOUL.md"),
        "AGENTS.md" => include_str!("../agent-brain-seed/AGENTS.md"),
        "USER.md" => include_str!("../agent-brain-seed/USER.md"),
        "TOOLS.md" => include_str!("../agent-brain-seed/TOOLS.md"),
        "MEMORY.md" => include_str!("../agent-brain-seed/MEMORY.md"),
        "IDENTITY.md" => include_str!("../agent-brain-seed/IDENTITY.md"),
        _ => return None,
    })
}

/// (date "YYYY-MM-DD", time "HH:MM") in WIB (UTC+7) for a unix timestamp.
/// Civil-from-days algorithm; no chrono dependency needed.
fn wib_date_time(ts: u64) -> (String, String) {
    let local = ts + 7 * 3600;
    let days = (local / 86400) as i64;
    let secs = local % 86400;
    let z = days + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    (format!("{y:04}-{m:02}-{d:02}"),
     format!("{:02}:{:02}", secs / 3600, (secs % 3600) / 60))
}
fn wib_today() -> String { wib_date_time(now_s()).0 }
fn wib_yesterday() -> String { wib_date_time(now_s().saturating_sub(86400)).0 }
fn daily_rel(date: &str) -> String { format!("memory/{date}.md") }

/// Strict brain-file allowlist: fixed names or memory/YYYY-MM-DD.md.
/// Anything else (../, absolute, other dirs) is rejected — no traversal.
fn brain_path(app: &App, file: &str) -> Option<PathBuf> {
    let f = file.trim().trim_start_matches('/');
    if BRAIN_FILES.contains(&f) {
        return Some(app.agent_workspace.join(f));
    }
    if let Some(rest) = f.strip_prefix("memory/") {
        if let Some(date) = rest.strip_suffix(".md") {
            let parts: Vec<&str> = date.split('-').collect();
            if parts.len() == 3
                && parts[0].len() == 4 && parts[1].len() == 2 && parts[2].len() == 2
                && parts.iter().all(|p| p.chars().all(|c| c.is_ascii_digit()))
            {
                return Some(app.agent_workspace.join("memory").join(rest));
            }
        }
    }
    None
}
fn brain_is_protected(file: &str) -> bool {
    BRAIN_PROTECTED.contains(&file.trim().trim_start_matches('/'))
}

/// Reject content that clearly carries a real secret. Deliberately
/// narrow (key blocks, assigned token/password values, known token
/// prefixes) so normal notes mentioning "password" still save.
fn secret_content_reason(content: &str) -> Option<String> {
    let c = content;
    let lower = c.to_lowercase();
    for pat in ["-----begin", "private key-----", "ssh-rsa aaaa", "ssh-ed25519 aaaa",
                "ghp_", "github_pat_", "sk-ant-", "xoxb-", "xoxp-", "akia"] {
        if lower.contains(pat) {
            return Some(format!("konten mengandung pola rahasia ({pat}…)"));
        }
    }
    for line in lower.lines() {
        for key in ["password", "passwd", "api_key", "apikey", "secret", "token"] {
            if let Some(rest) = line.split(key).nth(1) {
                let rest = rest.trim_start();
                if (rest.starts_with('=') || rest.starts_with(':'))
                    && rest[1..].trim().trim_matches(|ch| ch == '"' || ch == '\'' || ch == '`')
                        .len() >= 8
                    && !rest.contains("tidak") && !rest.contains("jangan")
                    && !rest.contains("hanya di") && !rest.contains("placeholder")
                    && !rest.contains("<") && !rest.contains("xxx")
                {
                    return Some(format!("konten mengandung nilai {key} yang tampak nyata"));
                }
            }
        }
    }
    None
}

fn brain_backup(path: &FsPath) {
    if path.exists() {
        let bak = path.with_extension(format!("md.bak-{}", now_s()));
        let _ = std::fs::copy(path, bak);
    }
}

/// Seed missing brain files (never overwrite), migrate legacy memory.md
/// into MEMORY.md on first creation, ensure today's daily log exists.
fn ensure_brain(app: &App) {
    let _ = std::fs::create_dir_all(app.agent_workspace.join("memory"));
    for name in BRAIN_FILES {
        let p = app.agent_workspace.join(name);
        if p.exists() {
            continue;
        }
        let mut content = brain_seed(name).unwrap_or("").to_string();
        if *name == "MEMORY.md" {
            if let Ok(old) = std::fs::read_to_string(app.agent_workspace.join("memory.md")) {
                let notes: Vec<&str> = old.lines()
                    .filter(|l| l.trim_start().starts_with("- ")).collect();
                if !notes.is_empty() {
                    content.push_str("\n## Migrasi dari memory.md lama\n");
                    content.push_str(&notes.join("\n"));
                    content.push('\n');
                }
            }
        }
        let _ = std::fs::write(&p, content);
    }
    let today = app.agent_workspace.join(daily_rel(&wib_today()));
    if !today.exists() {
        let _ = std::fs::write(&today,
            format!("# Log harian {}\n\nRingkasan sesi agent + catatan memory_write.\n", wib_today()));
    }
    // Legacy file kept for compatibility; created only if absent.
    let legacy = app.agent_workspace.join("memory.md");
    if !legacy.exists() {
        let _ = std::fs::write(&legacy,
            "# Agent memory (legacy)\n\nSudah dimigrasi ke MEMORY.md + memory/YYYY-MM-DD.md.\n");
    }
}

/// Write a brain file (append|replace) with caps, secret rejection and
/// backup-before-replace. Caller handles approval classification.
fn brain_write_file(app: &App, file: &str, content: &str, mode: &str)
    -> Result<String, String>
{
    let path = brain_path(app, file)
        .ok_or_else(|| format!("file brain '{file}' tidak di allowlist (SOUL/AGENTS/USER/TOOLS/MEMORY/IDENTITY.md atau memory/YYYY-MM-DD.md)"))?;
    if content.len() > BRAIN_MAX_CONTENT {
        return Err(format!("konten terlalu besar ({} > {} byte)", content.len(), BRAIN_MAX_CONTENT));
    }
    if let Some(reason) = secret_content_reason(content) {
        return Err(format!("DITOLAK: {reason}. Rahasia tidak pernah disimpan ke brain/memory."));
    }
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    match mode {
        "append" => {
            let cur = std::fs::metadata(&path).map(|m| m.len() as usize).unwrap_or(0);
            if cur + content.len() > BRAIN_MAX_CONTENT * 2 {
                return Err("file brain sudah terlalu besar; rapikan dulu via UI".into());
            }
            let mut f = std::fs::OpenOptions::new().create(true).append(true).open(&path)
                .map_err(|e| format!("ERROR brain_write: {e}"))?;
            if !content.starts_with('\n') { let _ = writeln!(f); }
            write!(f, "{content}").map_err(|e| format!("ERROR brain_write: {e}"))?;
            if !content.ends_with('\n') { let _ = writeln!(f); }
            Ok(format!("appended {} byte ke {file}", content.len()))
        }
        "replace" => {
            brain_backup(&path);
            std::fs::write(&path, content)
                .map_err(|e| format!("ERROR brain_write: {e}"))?;
            Ok(format!("{file} diganti ({} byte, backup dibuat)", content.len()))
        }
        other => Err(format!("mode '{other}' tidak dikenal (append|replace)")),
    }
}

fn brain_file_info(app: &App, file: &str) -> Value {
    let p = brain_path(app, file);
    let (size, modified) = p.as_ref()
        .and_then(|p| std::fs::metadata(p).ok())
        .map(|m| (m.len(), m.modified().ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_secs()).unwrap_or(0)))
        .unwrap_or((0, 0));
    json!({"file": file, "size": size, "modified": modified,
           "protected": brain_is_protected(file)})
}

fn brain_daily_files(app: &App) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(app.agent_workspace.join("memory"))
        .map(|rd| rd.flatten().filter_map(|e| e.file_name().into_string().ok())
            .filter(|n| n.ends_with(".md"))
            .map(|n| format!("memory/{n}")).collect())
        .unwrap_or_default();
    names.sort();
    names.reverse();
    names.truncate(30);
    names
}

/// Search MEMORY.md + daily logs + skills + past sessions for query
/// terms; return ranked, bounded snippets with sources.
fn memory_search(app: &App, query: &str) -> String {
    let terms: Vec<String> = query.to_lowercase()
        .split(|c: char| !c.is_alphanumeric() && c != '-' && c != '_')
        .filter(|t| t.len() >= 2).map(String::from).collect();
    if terms.is_empty() {
        return "ERROR: query kosong/terlalu pendek".into();
    }
    let mut sources: Vec<(String, String)> = Vec::new(); // (label, text)
    let mut push_file = |label: String, path: PathBuf| {
        if let Ok(t) = std::fs::read_to_string(&path) {
            sources.push((label, truncate(&t, 256_000)));
        }
    };
    push_file("MEMORY.md".into(), app.agent_workspace.join("MEMORY.md"));
    for f in brain_daily_files(app) {
        if let Some(p) = brain_path(app, &f) { push_file(f, p); }
    }
    for name in agent_skill_names(app) {
        push_file(format!("skill:{name}"),
            app.agent_workspace.join("agent-skills").join(format!("{name}.md")));
    }
    // Past sessions: task + final answer + event texts.
    if let Ok(rd) = std::fs::read_dir(&app.agent_sessions) {
        let mut files: Vec<PathBuf> = rd.flatten().map(|e| e.path())
            .filter(|p| p.extension().map(|x| x == "json").unwrap_or(false)).collect();
        files.sort();
        files.reverse();
        for p in files.into_iter().take(60) {
            if let Ok(t) = std::fs::read_to_string(&p) {
                if let Ok(v) = serde_json::from_str::<Value>(&t) {
                    let mut text = format!("task: {}\nfinal: {}\n",
                        v["task"].as_str().unwrap_or(""),
                        v["final_answer"].as_str().unwrap_or(""));
                    if let Some(evs) = v["events"].as_array() {
                        for e in evs {
                            if let Some(t) = e["text"].as_str() {
                                text.push_str(t);
                                text.push('\n');
                            }
                        }
                    }
                    sources.push((format!("session:{}", v["id"].as_str().unwrap_or("?")),
                                  truncate(&text, 256_000)));
                }
            }
        }
    }
    let mut hits: Vec<(usize, String)> = Vec::new();
    for (label, text) in &sources {
        for line in text.lines() {
            let l = line.trim();
            if l.len() < 3 { continue; }
            let low = l.to_lowercase();
            let score = terms.iter().filter(|t| low.contains(t.as_str())).count();
            if score > 0 {
                hits.push((score, format!("[{label}] {}", truncate(l, 300))));
            }
        }
    }
    if hits.is_empty() {
        return format!("memory_search: tidak ada hasil untuk '{query}' di MEMORY/log harian/skills/sesi lampau.");
    }
    hits.sort_by(|a, b| b.0.cmp(&a.0));
    hits.dedup_by(|a, b| a.1 == b.1);
    let total = hits.len();
    let shown: Vec<String> = hits.into_iter().take(20).map(|(_, s)| s).collect();
    truncate(&format!("memory_search '{query}': {total} baris cocok, {} ditampilkan:\n{}",
        shown.len(), shown.join("\n")), 6000)
}

/// Assemble brain excerpts for the system prompt, capped by backend ctx
/// (Glimmer 8192 gets ~6000 chars, Ollama 16384 ~9000, 32768 ~12000).
/// Returns (prompt section, [(file, loaded_chars, total_chars)]).
fn assemble_brain_prompt(app: &App, ctx_tokens: usize)
    -> (String, Vec<(String, usize, usize)>)
{
    ensure_brain(app);
    let total_cap: usize = if ctx_tokens >= 32768 { 12000 }
        else if ctx_tokens >= 16384 { 9000 } else { 6000 };
    let plan: Vec<(String, f64, bool)> = vec![
        ("SOUL.md".into(), 0.20, false),
        ("AGENTS.md".into(), 0.22, false),
        ("USER.md".into(), 0.10, false),
        ("TOOLS.md".into(), 0.18, false),
        ("MEMORY.md".into(), 0.18, true),
        (daily_rel(&wib_today()), 0.08, true),
        (daily_rel(&wib_yesterday()), 0.04, true),
    ];
    let mut out = String::new();
    let mut loaded = Vec::new();
    for (file, frac, tail) in plan {
        let cap = ((total_cap as f64) * frac) as usize;
        let text = brain_path(app, &file)
            .and_then(|p| std::fs::read_to_string(p).ok()).unwrap_or_default();
        if text.trim().is_empty() {
            loaded.push((file, 0, 0));
            continue;
        }
        let excerpt = if tail {
            truncate_head_tail(&text, cap)
        } else {
            truncate(&text, cap)
        };
        loaded.push((file.clone(), excerpt.chars().count(), text.chars().count()));
        out.push_str(&format!("\n--- {file} ---\n{excerpt}\n"));
    }
    (out, loaded)
}

/// Deterministic server-side daily-log append at session end — memory
/// does not depend on the model remembering to write.
fn append_daily_log(app: &App, id: &str, task: &str, model: &str,
                    status: &str, steps: u64, tools: &[String],
                    final_answer: &str) {
    ensure_brain(app);
    let (date, time) = wib_date_time(now_s());
    let mut tool_counts: Vec<String> = Vec::new();
    for t in tools {
        if let Some(e) = tool_counts.iter_mut().find(|e: &&mut String| e.starts_with(&format!("{t}×"))) {
            let n: usize = e.split('×').nth(1).and_then(|s| s.parse().ok()).unwrap_or(1);
            *e = format!("{t}×{}", n + 1);
        } else {
            tool_counts.push(format!("{t}×1"));
        }
    }
    let entry = format!(
        "\n## {time} WIB · {id} · {status} · {steps} step · {model}\n\
         - Task: {}\n- Tools: {}\n- Hasil: {}\n",
        truncate(&task.replace('\n', " "), 300),
        if tool_counts.is_empty() { "(none)".into() } else { tool_counts.join(", ") },
        truncate(&final_answer.replace('\n', " "), 500));
    let path = app.agent_workspace.join(daily_rel(&date));
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&path) {
        let _ = write!(f, "{entry}");
    }
}

const BLOCKED_PATTERNS: &[&str] = &[
    "lu-web-token", "id_rsa", "id_ed25519", "id_ecdsa", "/.ssh/", ".ssh/id",
    "credentials", "/etc/shadow", "shutdown", "reboot", "poweroff", "halt",
    "mkfs", "userdel", "useradd", "passwd", "ufw ", "iptables", "nft ",
    "sshd_config", "authorized_keys", "fork bomb", ":(){",
];

fn blocked_reason(cmd: &str) -> Option<String> {
    let c = cmd.to_lowercase();
    for p in BLOCKED_PATTERNS {
        if c.contains(p) {
            return Some(format!("blocked pattern: {p}"));
        }
    }
    // dd writing to a device
    if c.contains("dd ") && c.contains("of=/dev/") {
        return Some("blocked: dd to device".into());
    }
    // systemctl mutations except LU Web's own llama backends
    if c.contains("systemctl") {
        for verb in ["stop", "disable", "mask", "restart", "kill", "poweroff", "reboot"] {
            if c.contains(verb) && !c.contains("betelgeuse") && !c.contains("muse-glimmer") && !c.contains("qwensploit") {
                return Some(format!("blocked: systemctl {verb} on other services"));
            }
        }
    }
    // rm -rf outside workspace: absolute or parent paths
    if c.contains("rm ") && (c.contains("-rf") || c.contains("-fr") || c.contains("-r ")) {
        for tok in c.split_whitespace() {
            let t = tok.trim_matches(|ch| ch == '"' || ch == '\'' || ch == ';');
            if (t.starts_with('/') && !t.starts_with("/opt/lu-web/agent-workspace"))
                || t == ".." || t.starts_with("../") || t == "~" || t.starts_with("~/")
            {
                return Some(format!("blocked: recursive delete outside workspace ({t})"));
            }
        }
    }
    if c.contains("chmod -r 777 /") || c.contains("chown -r") && c.contains(" /") {
        return Some("blocked: recursive permission change on /".into());
    }
    None
}

/// Intrusive exec patterns: direct scanner/brute-force tools or login
/// attempts via exec must not bypass the kali_mcp approval gate.
/// Returns Some(reason) -> human approval always required, even with
/// auto-approve ON. Normal exec (dig, curl -I GET, openssl s_client,
/// ls, cat workspace files) stays auto.
fn exec_intrusive_reason(cmd: &str) -> Option<String> {
    let c = format!(" {} ", cmd.to_lowercase());
    for tool in ["hydra", "sqlmap", "nmap", "nikto", "gobuster", "dirb",
                 "wpscan", "metasploit", "msfconsole", "john", "hashcat",
                 "enum4linux", "medusa", "ncrack"] {
        // command position: start, or after ; & | ( ` or whitespace+path
        for pat in [format!(" {tool} "), format!(";{tool} "), format!("&{tool} "),
                    format!("|{tool} "), format!("({tool} "), format!("/{tool} "),
                    format!(" {tool}\t")] {
            if c.contains(&pat) {
                return Some(format!("exec menjalankan {tool} langsung — pakai kali_mcp (gate approval intrusif)"));
            }
        }
    }
    // Credential/login attempts: curl/wget POST with password-ish data,
    // Authorization basic auth guessing, sshpass, ftp/telnet login.
    let login_markers = ["password", "passwd", "pwd=", "username", "user_name",
        "login", "admin/admin", "sshpass", "-u admin", "--user admin"];
    let is_http_write = (c.contains("curl") || c.contains("wget"))
        && (c.contains("-x post") || c.contains("--request post")
            || c.contains(" -d ") || c.contains(" --data") || c.contains("-f ")
            || c.contains("--form") || c.contains("-u ") || c.contains("--user"));
    if is_http_write && login_markers.iter().any(|m| c.contains(m)) {
        return Some("exec percobaan login/kredensial via HTTP — wajib approval manusia".into());
    }
    if c.contains("sshpass") {
        return Some("exec sshpass (login dengan password) — wajib approval manusia".into());
    }
    None
}

fn secret_path(p: &str) -> bool {
    let l = p.to_lowercase();
    ["lu-web-token", "id_rsa", "id_ed25519", "id_ecdsa", "/.ssh/", "credential",
     "/etc/shadow", "authorized_keys", ".env", "private_key", "secret"]
        .iter().any(|x| l.contains(x))
}

fn audit(app: &App, session: &str, tool: &str, args: &Value, decision: &str, result: &str) {
    let line = json!({"ts": now_s(), "session": session, "tool": tool,
        "args": truncate(&args.to_string(), 500), "decision": decision,
        "result": truncate(result, 500)});
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&app.agent_audit) {
        let _ = writeln!(f, "{line}");
    }
}

fn agent_event(app: &App, run: &Arc<AgentRun>, ev: Value) {
    let snapshot = {
        let mut inner = run.inner.lock().unwrap();
        inner.events.push(ev);
        json!({"id": inner.id, "task": inner.task, "model": inner.model,
            "auto_approve": inner.auto_approve, "max_steps": inner.max_steps,
            "status": inner.status, "events": inner.events,
            "final_answer": inner.final_answer, "created": inner.created,
            "steps": inner.steps, "engine": inner.engine,
            "use_kali_mcp": inner.use_kali_mcp, "use_devops_mcp": inner.use_devops_mcp, "use_mikrotik_mcp": inner.use_mikrotik_mcp})
    };
    let id = snapshot["id"].as_str().unwrap_or("").to_string();
    let _ = std::fs::write(
        app.agent_sessions.join(format!("{id}.json")),
        serde_json::to_string_pretty(&snapshot).unwrap_or_default(),
    );
}
fn agent_set_status(run: &Arc<AgentRun>, status: &str) {
    run.inner.lock().unwrap().status = status.to_string();
}

async fn agent_info(State(app): State<Arc<App>>) -> Response {
    Json(json!({
        "tools": AGENT_TOOLS,
        "workspace": app.agent_workspace.to_string_lossy(),
        "sessions_dir": app.agent_sessions.to_string_lossy(),
        "audit_log": app.agent_audit.to_string_lossy(),
        "blocked_patterns": BLOCKED_PATTERNS,
        "approval_required": ["exec (approval mode / intrusive patterns always)", "write_file", "kali intrusive tools", "devops write tools (always)", "mikrotik write tools (always)", "brain_write SOUL/AGENTS/IDENTITY (always)"],
        "brain": {"files": BRAIN_FILES, "protected": BRAIN_PROTECTED,
            "daily": brain_daily_files(&app),
            "note": "loaded into every agent run, capped by backend ctx"},
        "context": {"betelgeuse_ctx": BETEL_CTX, "glimmer_ctx": GLIMMER_CTX,
            "qwensploit_ctx": QWEN_CTX, "ollama_agent_ctx": OLLAMA_AGENT_CTX,
            "compaction": "automatic, tool results capped 4000 chars head+tail"},
        "default_model": "qwen3-coder:30b",
        "tool_modes": {"default": "kali+devops+mikrotik on",
            "fields": ["use_kali_mcp", "use_devops_mcp", "use_mikrotik_mcp"],
            "agent_langsung": "semua toggle mati = tanpa MCP (native schema disembunyikan+ditolak, Hermes proxy deny per server)"},
        "devops_mcp": lu_mcp_health(8643).await,
        "mikrotik_mcp": lu_mcp_health(8644).await,
        "hermes": hermes_status(&app).await,
        "skills": agent_skill_names(&app),
        "kali": {"container": "lu-kali", "running": kali_container_running(),
            "api": "127.0.0.1:5000", "health": kali_healthy().await,
            "tools": KALI_TOOLS.iter().map(|t| json!({"name": t,
                "intrusive": KALI_INTRUSIVE.contains(t)})).collect::<Vec<_>>()},
    })).into_response()
}

async fn agent_sessions(State(app): State<Arc<App>>) -> Response {
    let mut items = Vec::new();
    if let Ok(rd) = std::fs::read_dir(&app.agent_sessions) {
        for e in rd.flatten() {
            if let Ok(txt) = std::fs::read_to_string(e.path()) {
                if let Ok(v) = serde_json::from_str::<Value>(&txt) {
                    items.push(json!({"id": v["id"], "task": truncate(v["task"].as_str().unwrap_or(""), 120),
                        "model": v["model"], "status": v["status"], "created": v["created"],
                        "steps": v["steps"], "engine": v["engine"],
                        "use_kali_mcp": v["use_kali_mcp"].as_bool().unwrap_or(true), "use_devops_mcp": v["use_devops_mcp"].as_bool().unwrap_or(true), "use_mikrotik_mcp": v["use_mikrotik_mcp"].as_bool().unwrap_or(true)}));
                }
            }
        }
    }
    items.sort_by(|a, b| b["created"].as_u64().cmp(&a["created"].as_u64()));
    items.truncate(50);
    Json(json!({"sessions": items})).into_response()
}

async fn agent_session(State(app): State<Arc<App>>, Path(id): Path<String>) -> Response {
    let id = sanitize(&id);
    // live run first (freshest), else persisted file
    let live = app.agent_runs.lock().unwrap().get(&id).cloned();
    if let Some(run) = live {
        let inner = run.inner.lock().unwrap();
        return Json(json!({"id": inner.id, "task": inner.task, "model": inner.model,
            "auto_approve": inner.auto_approve, "max_steps": inner.max_steps,
            "status": inner.status, "events": inner.events,
            "final_answer": inner.final_answer, "created": inner.created,
            "steps": inner.steps, "engine": inner.engine,
            "use_kali_mcp": inner.use_kali_mcp, "use_devops_mcp": inner.use_devops_mcp, "use_mikrotik_mcp": inner.use_mikrotik_mcp})).into_response();
    }
    match std::fs::read_to_string(app.agent_sessions.join(format!("{id}.json"))) {
        Ok(txt) => match serde_json::from_str::<Value>(&txt) {
            Ok(v) => Json(v).into_response(),
            Err(_) => err(StatusCode::INTERNAL_SERVER_ERROR, "session file rusak"),
        },
        Err(_) => err(StatusCode::NOT_FOUND, "session tidak ditemukan"),
    }
}

async fn agent_approve(State(app): State<Arc<App>>, Path(id): Path<String>, Json(body): Json<Value>) -> Response {
    let run = app.agent_runs.lock().unwrap().get(&sanitize(&id)).cloned();
    match run {
        Some(run) => {
            // Hermes engine: resolve via its run approval endpoint.
            let hermes_pending = {
                let mut h = run.hermes.lock().unwrap();
                match h.as_mut() {
                    Some(hs) => hs.pending.take().map(|p| (hs.run_id.clone(), p)),
                    None => None,
                }
            };
            if let Some((run_id, (prompt_id, generation))) = hermes_pending {
                let approved = body["approved"].as_bool().unwrap_or(false);
                let key = hermes_api_key();
                let resp = app.client
                    .post(format!("http://127.0.0.1:8642/v1/runs/{run_id}/approval"))
                    .bearer_auth(key)
                    .json(&json!({"request_id": prompt_id,
                        "execution_generation": generation,
                        "choice": if approved { "once" } else { "deny" }}))
                    .send().await;
                return match resp {
                    Ok(r) if r.status().is_success() => {
                        agent_set_status(&run, "running");
                        Json(json!({"ok": true, "approved": approved, "engine": "hermes"})).into_response()
                    }
                    Ok(r) => err(StatusCode::CONFLICT,
                        &format!("hermes approval HTTP {}", r.status())),
                    Err(e) => err(StatusCode::BAD_GATEWAY, &format!("hermes approval: {e}")),
                };
            }
            let tx = run.approval.lock().unwrap().take();
            match tx {
                Some(tx) => {
                    let approved = body["approved"].as_bool().unwrap_or(false);
                    let _ = tx.send(approved);
                    Json(json!({"ok": true, "approved": approved})).into_response()
                }
                None => err(StatusCode::CONFLICT, "tidak ada aksi menunggu approval"),
            }
        }
        None => err(StatusCode::NOT_FOUND, "session tidak ditemukan"),
    }
}

async fn agent_stop(State(app): State<Arc<App>>, Path(id): Path<String>) -> Response {
    let run = app.agent_runs.lock().unwrap().get(&sanitize(&id)).cloned();
    match run {
        Some(run) => {
            run.stop.store(true, Ordering::SeqCst);
            if let Some(pid) = *run.child_pid.lock().unwrap() {
                let _ = std::process::Command::new("kill")
                    .args(["-TERM", &format!("-{pid}")]).status();
                let _ = std::process::Command::new("kill")
                    .args(["-KILL", &format!("-{pid}")]).status();
            }
            if let Some(tx) = run.approval.lock().unwrap().take() {
                let _ = tx.send(false);
            }
            let hermes_run = run.hermes.lock().unwrap().as_ref().map(|h| h.run_id.clone());
            if let Some(run_id) = hermes_run {
                let _ = app.client
                    .post(format!("http://127.0.0.1:8642/v1/runs/{run_id}/stop"))
                    .bearer_auth(hermes_api_key()).json(&json!({})).send().await;
            }
            Json(json!({"ok": true})).into_response()
        }
        None => err(StatusCode::NOT_FOUND, "session tidak ditemukan"),
    }
}

async fn agent_audit(State(app): State<Arc<App>>) -> Response {
    let txt = std::fs::read_to_string(&app.agent_audit).unwrap_or_default();
    let lines: Vec<Value> = txt.lines().rev().take(100)
        .filter_map(|l| serde_json::from_str::<Value>(l).ok()).collect();
    Json(json!({"entries": lines})).into_response()
}

async fn agent_brain_list(State(app): State<Arc<App>>) -> Response {
    ensure_brain(&app);
    let mut files: Vec<Value> = BRAIN_FILES.iter()
        .map(|f| brain_file_info(&app, f)).collect();
    for f in brain_daily_files(&app) {
        files.push(brain_file_info(&app, &f));
    }
    Json(json!({"files": files,
        "protected": BRAIN_PROTECTED,
        "note": "SOUL/AGENTS/IDENTITY: brain_write agent selalu approval; edit UI langsung tersimpan dgn backup"})).into_response()
}

async fn agent_brain_get(State(app): State<Arc<App>>, Path(file): Path<String>) -> Response {
    ensure_brain(&app);
    match brain_path(&app, &file) {
        Some(p) => match std::fs::read_to_string(&p) {
            Ok(content) => {
                let mut info = brain_file_info(&app, &file);
                info["content"] = json!(content);
                Json(info).into_response()
            }
            Err(_) => err(StatusCode::NOT_FOUND, "file brain tidak ditemukan"),
        },
        None => err(StatusCode::BAD_REQUEST,
            "file tidak di allowlist brain (SOUL/AGENTS/USER/TOOLS/MEMORY/IDENTITY.md atau memory/YYYY-MM-DD.md)"),
    }
}

async fn agent_brain_put(State(app): State<Arc<App>>, Path(file): Path<String>,
                         Json(body): Json<Value>) -> Response {
    ensure_brain(&app);
    let content = body["content"].as_str().unwrap_or("");
    if brain_path(&app, &file).is_none() {
        return err(StatusCode::BAD_REQUEST,
            "file tidak di allowlist brain (path traversal ditolak)");
    }
    match brain_write_file(&app, &file, content, "replace") {
        Ok(msg) => {
            audit(&app, "(ui)", "brain_write",
                  &json!({"file": file, "bytes": content.len()}), "ui-save", &msg);
            let mut info = brain_file_info(&app, &file);
            info["ok"] = json!(true);
            info["message"] = json!(msg);
            Json(info).into_response()
        }
        Err(e) => err(StatusCode::BAD_REQUEST, e),
    }
}

async fn agent_memory_search(State(app): State<Arc<App>>,
                             Query(q): Query<HashMap<String, String>>) -> Response {
    ensure_brain(&app);
    let query = q.get("q").cloned().unwrap_or_default();
    Json(json!({"query": query, "result": memory_search(&app, &query)})).into_response()
}

/// Tool schemas offered to the native model. In agent-langsung mode
/// (use_kali=false) kali_mcp/kali_tools are not offered at all.
fn tool_schemas(modes: McpModes) -> Value {
    let f = |name: &str, desc: &str, props: Value, req: Value| {
        json!({"type": "function", "function": {"name": name, "description": desc,
            "parameters": {"type": "object", "properties": props, "required": req}}})
    };
    let mut tools = json!([
        f("exec", "Run a shell command on the server (bash), workdir = agent workspace. Returns stdout+stderr and exit code. Scanner/brute-force tools (nmap, hydra, sqlmap, nikto, gobuster, dirb, wpscan, metasploit, john) and login attempts via exec ALWAYS need human approval — use kali_mcp for security tools instead.",
          json!({"command": {"type": "string"}, "timeout_s": {"type": "integer", "description": "default 120, max 600"}}),
          json!(["command"])),
        f("read_file", "Read a text file (absolute path, or relative to agent workspace). Secret files are blocked.",
          json!({"path": {"type": "string"}}), json!(["path"])),
        f("write_file", "Write a text file inside the agent workspace only (relative path). Creates parent dirs.",
          json!({"path": {"type": "string"}, "content": {"type": "string"}}), json!(["path", "content"])),
        f("list_dir", "List a directory (absolute, or relative to agent workspace).",
          json!({"path": {"type": "string"}}), json!([])),
        f("http_fetch", "HTTP GET a public URL and return its text (HTML stripped, truncated).",
          json!({"url": {"type": "string"}}), json!(["url"])),
        f("web_search", "Search the web (Bing; DuckDuckGo is TLS-blocked from this server). Returns result titles, URLs, snippets. If it errors, do not retry repeatedly — continue with other tools.",
          json!({"query": {"type": "string"}}), json!(["query"])),
        f("generate_image", "Generate an image with FLUX.2 klein via ComfyUI. Returns media path shown in Gallery.",
          json!({"prompt": {"type": "string"}, "width": {"type": "integer"}, "height": {"type": "integer"}}),
          json!(["prompt"])),
        f("system_info", "GPU/VRAM, disk, RAM and key service status of this server.",
          json!({}), json!([])),
        f("memory_read", "Read your persistent memory (MEMORY.md + today's daily log). Your brain files (SOUL/AGENTS/USER/TOOLS/MEMORY) are already loaded in the system prompt; use memory_search for older detail.",
          json!({}), json!([])),
        f("memory_write", "Save a note to memory: always appended to today's daily log memory/YYYY-MM-DD.md; set durable=true for facts/preferences/decisions that must also go into long-term MEMORY.md. Never store secrets/tokens/passwords.",
          json!({"note": {"type": "string"}, "durable": {"type": "boolean", "description": "also save to MEMORY.md"}}), json!(["note"])),
        f("memory_search", "Search your memory across MEMORY.md, daily logs, skills and past sessions. Use before answering questions about earlier work/decisions or when the loaded brain excerpt is not enough.",
          json!({"query": {"type": "string"}}), json!(["query"])),
        f("brain_read", "Read one brain file: SOUL.md, AGENTS.md, USER.md, TOOLS.md, MEMORY.md, IDENTITY.md or memory/YYYY-MM-DD.md.",
          json!({"file": {"type": "string"}}), json!(["file"])),
        f("brain_write", "Write a brain file (mode append|replace, replace keeps a backup). MEMORY/USER/TOOLS/daily log: allowed. SOUL/AGENTS/IDENTITY: ALWAYS needs human approval. Secret-looking content is rejected.",
          json!({"file": {"type": "string"}, "content": {"type": "string"},
                 "mode": {"type": "string", "enum": ["append", "replace"]}}),
          json!(["file", "content"])),
        f("skill_list", "List your saved procedure skills (agent-skills/*.md) from previous sessions.",
          json!({}), json!([])),
        f("skill_read", "Read one saved skill by name (without .md).",
          json!({"name": {"type": "string"}}), json!(["name"])),
        f("skill_write", "Save/update a reusable procedure skill (agent-skills/<name>.md) so future sessions can repeat it.",
          json!({"name": {"type": "string"}, "content": {"type": "string"}}), json!(["name", "content"])),
        f("kali_tools", "Compact list of the 12 Kali MCP tools + core arguments. Optional: skill kali-mcp-usage already documents the same formats, so calling this every session is not required.",
          json!({}), json!([])),
        f("kali_mcp", "Call one Kali MCP tool in the lu-kali container for AUTHORIZED security testing only (own/in-scope targets; read skill security-scope-and-rules + kali-mcp-usage first, start with server_health). Read-only scans: server_health, nmap_scan {target, scan_type flag like -sV, ports}, gobuster_scan {url}, dirb_scan {url}, nikto_scan {target}, wpscan_analyze {url}, enum4linux_scan {target}. Intrusive (sqlmap_scan, hydra_attack, john_crack, metasploit_run, execute_command) ALWAYS need human approval. Shared work dir: /work in container.",
          json!({"tool": {"type": "string", "enum": KALI_TOOLS},
                 "arguments": {"type": "object", "description": "tool arguments per kali-mcp-usage skill / kali_tools"},
                 "timeout_s": {"type": "integer", "description": "default 300, max 900"}}),
          json!(["tool"])),
        f("devops_tools", "Compact list of DevOps MCP tools. Skill devops-mcp-usage documents the same.",
          json!({}), json!([])),
        f("devops_mcp", "Call DevOps MCP (docker/systemd/ports/disk/http/dns/ssl/webserver on this host). Read tools auto; write tools (docker_restart/start/stop, service_restart/reload, webserver_reload) ALWAYS human approval. No shell/delete/prune. Read skill devops-mcp-usage first for infra tasks.",
          json!({"tool": {"type": "string", "enum": DEVOPS_TOOLS},
                 "arguments": {"type": "object"}}), json!(["tool"])),
        f("mikrotik_tools", "Compact list of MikroTik MCP tools. Skill mikrotik-mcp-usage documents the same.",
          json!({}), json!([])),
        f("mikrotik_mcp", "Call MikroTik MCP (RouterOS REST) for configured devices. Read tools auto; write tools (interface/firewall disable, address-list add/remove) ALWAYS human approval. device_list first. Credentials are never returned. Read skill mikrotik-mcp-usage first.",
          json!({"tool": {"type": "string", "enum": MIKROTIK_TOOLS},
                 "arguments": {"type": "object"}}), json!(["tool"])),
    ]);
    if !modes.kali || !modes.devops || !modes.mikrotik {
        if let Some(arr) = tools.as_array_mut() {
            arr.retain(|t| {
                let n = t.pointer("/function/name").and_then(|v| v.as_str()).unwrap_or("");
                !( (!modes.kali && matches!(n, "kali_mcp"|"kali_tools"))
                || (!modes.devops && matches!(n, "devops_mcp"|"devops_tools"))
                || (!modes.mikrotik && matches!(n, "mikrotik_mcp"|"mikrotik_tools")) )
            });
        }
    }
    if !modes.kali {
        // Direct mode: exec description must not point at kali_mcp.
        if let Some(arr) = tools.as_array_mut() {
            for t in arr.iter_mut() {
                if t.pointer("/function/name").and_then(|v| v.as_str()) == Some("exec") {
                    t["function"]["description"] = json!(
                        "Run a shell command on the server (bash), workdir = agent workspace. Returns stdout+stderr and exit code. Mode Agent langsung (tanpa MCP): kerjakan sendiri via exec. Scanner/brute-force tools (nmap, hydra, sqlmap, nikto, gobuster, dirb, wpscan, metasploit, john) and login attempts via exec ALWAYS need human approval.");
                }
            }
        }
        if let Some(arr) = tools.as_array_mut() {
            arr.retain(|t| !matches!(
                t.pointer("/function/name").and_then(|v| v.as_str()),
                Some("kali_mcp") | Some("kali_tools")));
        }
    }
    tools
}

fn resolve_read(app: &App, path: &str) -> PathBuf {
    let p = FsPath::new(path);
    if p.is_absolute() { p.to_path_buf() } else { app.agent_workspace.join(p) }
}

async fn tool_exec(app: &App, run: &Arc<AgentRun>, args: &Value) -> String {
    let cmd = args["command"].as_str().unwrap_or("").to_string();
    if cmd.trim().is_empty() {
        return "ERROR: empty command".into();
    }
    if let Some(reason) = blocked_reason(&cmd) {
        return format!("BLOCKED: {reason}. This command is hard-blocked and cannot be approved.");
    }
    let timeout = args["timeout_s"].as_u64().unwrap_or(120).clamp(1, 600);
    use std::os::unix::process::CommandExt;
    let mut command = tokio::process::Command::new("bash");
    command
        .arg("-c").arg(&cmd)
        .current_dir(&app.agent_workspace)
        .env("TZ", "Asia/Jakarta")
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    command.as_std_mut().process_group(0);
    let child = match command.spawn() {
        Ok(c) => c,
        Err(e) => return format!("ERROR spawning: {e}"),
    };
    if let Some(pid) = child.id() {
        *run.child_pid.lock().unwrap() = Some(pid);
    }
    let out = tokio::time::timeout(std::time::Duration::from_secs(timeout), child.wait_with_output()).await;
    *run.child_pid.lock().unwrap() = None;
    match out {
        Ok(Ok(o)) => {
            let mut txt = String::from_utf8_lossy(&o.stdout).to_string();
            let errtxt = String::from_utf8_lossy(&o.stderr).to_string();
            if !errtxt.trim().is_empty() {
                txt.push_str("\n[stderr]\n");
                txt.push_str(&errtxt);
            }
            format!("exit_code={}\n{}", o.status.code().unwrap_or(-1), truncate(&txt, 8000))
        }
        Ok(Err(e)) => format!("ERROR: {e}"),
        Err(_) => format!("ERROR: command timed out after {timeout}s (killed)"),
    }
}

fn strip_html(html: &str) -> String {
    let mut out = String::new();
    let mut in_tag = false;
    let mut skip = 0usize; // inside script/style
    let lower = html.to_lowercase();
    let bytes: Vec<char> = html.chars().collect();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == '<' {
            let rest: String = lower.chars().skip(i).take(10).collect();
            if rest.starts_with("<script") || rest.starts_with("<style") { skip += 1; }
            if rest.starts_with("</script") || rest.starts_with("</style") { skip = skip.saturating_sub(1); }
            in_tag = true;
        } else if bytes[i] == '>' {
            in_tag = false;
            out.push(' ');
        } else if !in_tag && skip == 0 {
            out.push(bytes[i]);
        }
        i += 1;
    }
    let decoded = out.replace("&amp;", "&").replace("&lt;", "<").replace("&gt;", ">")
        .replace("&quot;", "\"").replace("&#39;", "'").replace("&nbsp;", " ");
    decoded.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Minimal MCP client over stdio: spawn the mcp-server bridge inside the
/// lu-kali container (docker exec, argv only — no shell, so tool arguments
/// can never inject host commands), JSON-RPC initialize + tools/list|call.
async fn kali_mcp_rpc(run: &Arc<AgentRun>, method: &str, params: Value, timeout_s: u64) -> String {
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt};
    let mut command = tokio::process::Command::new("docker");
    command
        .args(["exec", "-i", "lu-kali", "mcp-server", "--server", "http://127.0.0.1:5000"])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.as_std_mut().process_group(0);
    }
    let mut child = match command.spawn() {
        Ok(c) => c,
        Err(e) => return format!("ERROR spawning kali MCP bridge (docker exec lu-kali): {e}"),
    };
    if let Some(pid) = child.id() {
        *run.child_pid.lock().unwrap() = Some(pid);
    }
    let mut stdin = child.stdin.take().unwrap();
    let stdout = child.stdout.take().unwrap();
    let mut lines = tokio::io::BufReader::new(stdout).lines();
    let deadline = std::time::Duration::from_secs(timeout_s.clamp(5, 900));
    let work = async {
        let init = json!({"jsonrpc": "2.0", "id": 1, "method": "initialize",
            "params": {"protocolVersion": "2024-11-05", "capabilities": {},
                "clientInfo": {"name": "lu-web-agent", "version": env!("CARGO_PKG_VERSION")}}});
        stdin.write_all(format!("{init}\n").as_bytes()).await
            .map_err(|e| format!("ERROR writing MCP initialize: {e}"))?;
        stdin.flush().await.ok();
        // Wait for initialize response (id 1), skipping notifications/logs.
        loop {
            match lines.next_line().await {
                Ok(Some(line)) => {
                    if let Ok(v) = serde_json::from_str::<Value>(&line) {
                        if v["id"].as_u64() == Some(1) {
                            if v.get("error").is_some() {
                                return Err(format!("ERROR MCP initialize: {}", truncate(&v["error"].to_string(), 500)));
                            }
                            break;
                        }
                    }
                }
                Ok(None) => return Err("ERROR kali MCP bridge closed during initialize (container lu-kali running?)".into()),
                Err(e) => return Err(format!("ERROR reading MCP bridge: {e}")),
            }
        }
        let notif = json!({"jsonrpc": "2.0", "method": "notifications/initialized"});
        stdin.write_all(format!("{notif}\n").as_bytes()).await
            .map_err(|e| format!("ERROR writing MCP initialized: {e}"))?;
        let req = json!({"jsonrpc": "2.0", "id": 2, "method": method, "params": params});
        stdin.write_all(format!("{req}\n").as_bytes()).await
            .map_err(|e| format!("ERROR writing MCP {method}: {e}"))?;
        stdin.flush().await.ok();
        loop {
            match lines.next_line().await {
                Ok(Some(line)) => {
                    if let Ok(v) = serde_json::from_str::<Value>(&line) {
                        if v["id"].as_u64() == Some(2) {
                            if let Some(err) = v.get("error") {
                                return Ok(format!("ERROR MCP {method}: {}", truncate(&err.to_string(), 1000)));
                            }
                            let result = v.get("result").cloned().unwrap_or(json!(null));
                            // tools/call: flatten text content blocks.
                            if let Some(content) = result["content"].as_array() {
                                let texts: Vec<String> = content.iter()
                                    .filter_map(|c| c["text"].as_str().map(String::from)).collect();
                                if !texts.is_empty() {
                                    let prefix = if result["isError"].as_bool().unwrap_or(false) {
                                        "ERROR (tool reported): "
                                    } else { "" };
                                    return Ok(format!("{prefix}{}", truncate(&texts.join("\n"), 24000)));
                                }
                            }
                            return Ok(truncate(&serde_json::to_string_pretty(&result).unwrap_or_default(), 24000));
                        }
                    }
                }
                Ok(None) => return Err(format!("ERROR kali MCP bridge closed during {method}")),
                Err(e) => return Err(format!("ERROR reading MCP bridge: {e}")),
            }
        }
    };
    let out = tokio::time::timeout(deadline, work).await;
    let _ = child.kill().await;
    *run.child_pid.lock().unwrap() = None;
    match out {
        Ok(Ok(t)) => t,
        Ok(Err(e)) => e,
        Err(_) => format!("ERROR kali MCP {method} timed out after {}s (bridge killed; in-container tool may still finish)", deadline.as_secs()),
    }
}

async fn run_tool(app: &Arc<App>, run: &Arc<AgentRun>, name: &str, args: &Value) -> String {
    {
        let inner = run.inner.lock().unwrap();
        let blocked = (matches!(name, "kali_mcp"|"kali_tools") && !inner.use_kali_mcp)
            || (matches!(name, "devops_mcp"|"devops_tools") && !inner.use_devops_mcp)
            || (matches!(name, "mikrotik_mcp"|"mikrotik_tools") && !inner.use_mikrotik_mcp);
        if blocked {
            return format!("BLOCKED: MCP untuk {name} dimatikan sesi ini (toggle MCP). Kerjakan sendiri dengan exec/file/web_search/http_fetch/memory/skills.");
        }
    }
    match name {
        "exec" => tool_exec(app, run, args).await,
        "read_file" => {
            let path = args["path"].as_str().unwrap_or("");
            if secret_path(path) {
                return "BLOCKED: secret file path".into();
            }
            let p = resolve_read(app, path);
            match std::fs::read_to_string(&p) {
                Ok(t) => truncate(&t, 12000),
                Err(e) => format!("ERROR reading {}: {e}", p.display()),
            }
        }
        "write_file" => {
            let path = args["path"].as_str().unwrap_or("");
            let content = args["content"].as_str().unwrap_or("");
            let p = FsPath::new(path);
            if p.is_absolute() || path.contains("..") {
                return "BLOCKED: write_file only allows relative paths inside the agent workspace".into();
            }
            let target = app.agent_workspace.join(p);
            if let Some(parent) = target.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            match std::fs::write(&target, content) {
                Ok(_) => format!("wrote {} bytes to {}", content.len(), target.display()),
                Err(e) => format!("ERROR writing: {e}"),
            }
        }
        "list_dir" => {
            let path = args["path"].as_str().unwrap_or(".");
            if secret_path(path) {
                return "BLOCKED: secret path".into();
            }
            let p = resolve_read(app, path);
            match std::fs::read_dir(&p) {
                Ok(rd) => {
                    let mut lines: Vec<String> = rd.flatten().map(|e| {
                        let md = e.metadata().ok();
                        let kind = if md.as_ref().map(|m| m.is_dir()).unwrap_or(false) { "dir " } else { "file" };
                        format!("{kind} {} ({} bytes)", e.file_name().to_string_lossy(),
                            md.map(|m| m.len()).unwrap_or(0))
                    }).collect();
                    lines.sort();
                    truncate(&lines.join("\n"), 6000)
                }
                Err(e) => format!("ERROR listing {}: {e}", p.display()),
            }
        }
        "http_fetch" => {
            let url = args["url"].as_str().unwrap_or("");
            if !(url.starts_with("http://") || url.starts_with("https://")) {
                return "ERROR: only http(s) URLs".into();
            }
            let client = reqwest::Client::builder()
                .timeout(std::time::Duration::from_secs(30))
                .user_agent("Mozilla/5.0 (LU Web agent)")
                .build().unwrap();
            match client.get(url).send().await {
                Ok(r) => {
                    let status = r.status();
                    match r.text().await {
                        Ok(t) => format!("HTTP {status}\n{}", truncate(&strip_html(&t), 8000)),
                        Err(e) => format!("ERROR reading body: {e}"),
                    }
                }
                Err(e) => format!("ERROR fetching: {e}"),
            }
        }
        "web_search" => {
            // DuckDuckGo is unreachable from your-server (DNS resolves to a
            // local filter address serving a self-signed cert ->
            // "error sending request", verified 2026-12-20). Bing
            // answers 200 from your-server, so it is the primary engine;
            // DuckDuckGo html is tried only if Bing fails.
            let q = args["query"].as_str().unwrap_or("");
            let enc = |s: &str| s.bytes().map(|b| match b {
                b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' =>
                    (b as char).to_string(),
                b' ' => "+".to_string(),
                _ => format!("%{b:02X}"),
            }).collect::<String>();
            let strip = |h: &str| {
                let mut out = String::new();
                let mut in_tag = false;
                for ch in h.chars() {
                    match ch {
                        '<' => in_tag = true,
                        '>' => in_tag = false,
                        _ if !in_tag => out.push(ch),
                        _ => {}
                    }
                }
                out.replace("&amp;", "&").replace("&lt;", "<").replace("&gt;", ">")
                    .replace("&quot;", "\"").replace("&#39;", "'")
                    .replace("&#183;", "·").replace("&nbsp;", " ")
                    .split_whitespace().collect::<Vec<_>>().join(" ")
            };
            let client = reqwest::Client::builder()
                .timeout(std::time::Duration::from_secs(30))
                .user_agent("Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0 Safari/537.36")
                .build().unwrap();
            let mut last_err = String::new();
            let mut results: Vec<String> = Vec::new();
            // Primary: Bing
            let bing = format!("https://www.bing.com/search?q={}&count=8", enc(q));
            match client.get(&bing).send().await {
                Ok(r) if r.status().is_success() => match r.text().await {
                    Ok(html) => {
                        for chunk in html.split("<h2").skip(1).take(8) {
                            let href = chunk.split("href=\"").nth(1)
                                .and_then(|s| s.split('"').next()).unwrap_or("")
                                .replace("&amp;", "&");
                            let title = chunk.split('>').nth(2)
                                .and_then(|s| s.split("</a>").next())
                                .map(|s| strip(s)).unwrap_or_default();
                            // Bing ck/a redirect carries u=a1<base64url real URL>
                            let link = href.split("u=a1").nth(1)
                                .and_then(|u| u.split('&').next())
                                .and_then(|u| base64::engine::general_purpose::URL_SAFE_NO_PAD
                                    .decode(u.trim_end_matches('=')).ok())
                                .map(|b| String::from_utf8_lossy(&b).to_string())
                                .unwrap_or_else(|| href.clone());
                            let snippet = chunk.split("<p").nth(1)
                                .and_then(|s| s.split('>').nth(1))
                                .and_then(|s| s.split("</p>").next())
                                .map(|s| strip(s)).unwrap_or_default();
                            if !title.is_empty() && link.starts_with("http") {
                                results.push(format!("- {title}\n  {link}\n  {}",
                                    truncate(&snippet, 220)));
                            }
                        }
                        if results.is_empty() {
                            last_err = "Bing returned no parseable results".into();
                        }
                    }
                    Err(e) => last_err = format!("Bing body: {e}"),
                },
                Ok(r) => last_err = format!("Bing HTTP {}", r.status()),
                Err(e) => last_err = format!("Bing request: {e}"),
            }
            // Fallback: DuckDuckGo html (known TLS-blocked here, cheap to try)
            if results.is_empty() {
                let ddg = format!("https://html.duckduckgo.com/html/?q={}", enc(q));
                if let Ok(r) = client.get(&ddg).send().await {
                    if let Ok(html) = r.text().await {
                        for part in html.split("result__a").skip(1).take(8) {
                            let href = part.split("href=\"").nth(1)
                                .and_then(|s| s.split('"').next()).unwrap_or("");
                            let title = part.split('>').nth(1)
                                .and_then(|s| s.split('<').next()).unwrap_or("").trim();
                            if !title.is_empty() {
                                results.push(format!("- {title}\n  {href}"));
                            }
                        }
                    }
                }
            }
            if results.is_empty() {
                format!("ERROR web_search failed ({last_err}; DuckDuckGo TLS-blocked from this server). \
                         Do not retry web_search repeatedly — continue with other tools or http_fetch a known URL.")
            } else {
                format!("web_search results (Bing):\n{}", results.join("\n"))
            }
        }
        "generate_image" => {
            let prompt = args["prompt"].as_str().unwrap_or("").to_string();
            let req = json!({"lane": "image", "model": "flux", "prompt": prompt,
                "width": args["width"].as_i64().unwrap_or(1280),
                "height": args["height"].as_i64().unwrap_or(720), "steps": 4, "seed": -1});
            stop_llama_backends();
            unload_other_models(app, "").await;
            let graph = graph_image(&req);
            let resp = app.client.post(format!("{}/prompt", app.comfy))
                .json(&json!({"prompt": graph, "client_id": "lu-web-agent"})).send().await;
            let pid = match resp {
                Ok(r) => {
                    let b: Value = r.json().await.unwrap_or(json!({}));
                    match b["prompt_id"].as_str() {
                        Some(p) => p.to_string(),
                        None => return format!("ERROR comfyui submit: {b}"),
                    }
                }
                Err(e) => return format!("ERROR comfyui: {e}"),
            };
            for _ in 0..200 {
                if run.stop.load(Ordering::SeqCst) {
                    return "stopped by user while generating".into();
                }
                tokio::time::sleep(std::time::Duration::from_secs(3)).await;
                if let Some(hist) = get_json(app, &format!("{}/history/{pid}", app.comfy)).await {
                    if let Some(entry) = hist.get(&pid) {
                        let mut files = Vec::new();
                        if let Some(outputs) = entry["outputs"].as_object() {
                            for (_, out) in outputs {
                                if let Some(arr) = out["images"].as_array() {
                                    for f in arr {
                                        let sub = f["subfolder"].as_str().unwrap_or("");
                                        let name = f["filename"].as_str().unwrap_or("");
                                        files.push(if sub.is_empty() { name.to_string() }
                                                   else { format!("{sub}/{name}") });
                                    }
                                }
                            }
                        }
                        return format!("image generated: {} (visible in Gallery, media path /media/{})",
                            files.join(", "), files.first().cloned().unwrap_or_default());
                    }
                }
            }
            "ERROR: image generation timed out (600s)".into()
        }
        "system_info" => {
            let disk = std::process::Command::new("df").args(["-h", "/", "/media/RAID"])
                .output().map(|o| String::from_utf8_lossy(&o.stdout).to_string()).unwrap_or_default();
            let mem = std::process::Command::new("free").arg("-h")
                .output().map(|o| String::from_utf8_lossy(&o.stdout).to_string()).unwrap_or_default();
            let svcs = ["lu-web", "comfyui", "ollama", "betelgeuse", "muse-glimmer", "qwensploit", "lu-desktop"]
                .iter().map(|s| format!("{s}={}", if service_active(s) { "active" } else { "inactive" }))
                .collect::<Vec<_>>().join(", ");
            format!("GPU: {}\nServices: {svcs}\nDisk:\n{disk}\nMemory:\n{mem}", gpu_info())
        }
        "memory_read" => {
            ensure_brain(app);
            let mem = std::fs::read_to_string(app.agent_workspace.join("MEMORY.md"))
                .unwrap_or_default();
            let today = std::fs::read_to_string(
                app.agent_workspace.join(daily_rel(&wib_today()))).unwrap_or_default();
            truncate(&format!("--- MEMORY.md ---\n{mem}\n--- {} ---\n{}",
                daily_rel(&wib_today()), truncate_head_tail(&today, 3000)), 8000)
        }
        "memory_write" => {
            ensure_brain(app);
            let note = args["note"].as_str().unwrap_or("").trim();
            let durable = args["durable"].as_bool().unwrap_or(false);
            if note.is_empty() {
                return "ERROR: note kosong".into();
            }
            if let Some(reason) = secret_content_reason(note) {
                return format!("DITOLAK: {reason}. Rahasia tidak pernah disimpan ke memory.");
            }
            let (date, time) = wib_date_time(now_s());
            let daily = daily_rel(&date);
            let mut saved = Vec::new();
            match brain_write_file(app, &daily,
                    &format!("- [{time} WIB] {note}"), "append") {
                Ok(_) => saved.push(daily),
                Err(e) => return format!("ERROR memory_write: {e}"),
            }
            if durable {
                match brain_write_file(app, "MEMORY.md",
                        &format!("- [{date}] {note}"), "append") {
                    Ok(_) => saved.push("MEMORY.md".into()),
                    Err(e) => return format!("ERROR memory_write durable: {e}"),
                }
            }
            format!("note saved to {}", saved.join(" + "))
        }
        "memory_search" => {
            ensure_brain(app);
            memory_search(app, args["query"].as_str().unwrap_or(""))
        }
        "brain_read" => {
            ensure_brain(app);
            let file = args["file"].as_str().unwrap_or("");
            match brain_path(app, file) {
                Some(p) => std::fs::read_to_string(&p)
                    .map(|t| truncate(&t, 12000))
                    .unwrap_or_else(|e| format!("ERROR brain_read {file}: {e}")),
                None => format!("ERROR: file brain '{file}' tidak di allowlist"),
            }
        }
        "brain_write" => {
            ensure_brain(app);
            let file = args["file"].as_str().unwrap_or("");
            let content = args["content"].as_str().unwrap_or("");
            let mode = args["mode"].as_str().unwrap_or("append");
            match brain_write_file(app, file, content, mode) {
                Ok(msg) => msg,
                Err(e) => format!("ERROR: {e}"),
            }
        }
        "skill_list" => {
            let dir = app.agent_workspace.join("agent-skills");
            match std::fs::read_dir(&dir) {
                Ok(rd) => {
                    let names: Vec<String> = rd.flatten()
                        .filter_map(|e| e.file_name().into_string().ok())
                        .filter(|n| n.ends_with(".md")).collect();
                    if names.is_empty() { "(no skills saved yet)".into() } else { names.join("\n") }
                }
                Err(_) => "(no skills saved yet)".into(),
            }
        }
        "skill_read" => {
            let name = args["name"].as_str().unwrap_or("").trim().trim_end_matches(".md");
            if name.is_empty() || name.contains('/') || name.contains("..") {
                "ERROR: bad skill name".into()
            } else {
                std::fs::read_to_string(app.agent_workspace.join("agent-skills").join(format!("{name}.md")))
                    .map(|t| truncate(&t, 8000)).unwrap_or_else(|e| format!("ERROR skill_read: {e}"))
            }
        }
        "skill_write" => {
            let name = args["name"].as_str().unwrap_or("").trim().trim_end_matches(".md");
            let content = args["content"].as_str().unwrap_or("");
            if name.is_empty() || name.contains('/') || name.contains("..") || content.is_empty() {
                "ERROR: bad skill name/content".into()
            } else {
                let dir = app.agent_workspace.join("agent-skills");
                let _ = std::fs::create_dir_all(&dir);
                match std::fs::write(dir.join(format!("{name}.md")), content) {
                    Ok(_) => format!("skill saved: agent-skills/{name}.md"),
                    Err(e) => format!("ERROR skill_write: {e}"),
                }
            }
        }
        "kali_tools" => {
            // Verify MCP tools/list server-side, but return only the
            // compact summary to the model (full schema ~12k chars
            // bloated agent context and helped kill a real session).
            let full = kali_mcp_rpc(run, "tools/list", json!({}), 60).await;
            if full.starts_with("ERROR") {
                format!("{full}\n{KALI_TOOLS_SUMMARY}")
            } else {
                let n = KALI_TOOLS.iter().filter(|t| full.contains(&format!("\"{t}\""))).count();
                format!("(MCP tools/list verified server-side: {n} tools)\n{KALI_TOOLS_SUMMARY}")
            }
        }
        "kali_mcp" => {
            let tool = args["tool"].as_str().unwrap_or("");
            if !KALI_TOOLS.contains(&tool) {
                return format!("ERROR: kali tool '{tool}' not in allowlist {:?}", KALI_TOOLS);
            }
            let arguments = args.get("arguments").cloned().unwrap_or(json!({}));
            if !arguments.is_object() {
                return "ERROR: kali_mcp arguments must be an object".into();
            }
            if arguments.to_string().len() > 20000 {
                return "ERROR: kali_mcp arguments too large (>20000 chars)".into();
            }
            let arguments = match normalize_kali_args(tool, &arguments) {
                Ok(a) => a,
                Err(e) => return e,
            };
            let timeout = args["timeout_s"].as_u64().unwrap_or(300).clamp(10, 900);
            kali_mcp_rpc(run, "tools/call",
                json!({"name": tool, "arguments": arguments}), timeout).await
        }
        "devops_tools" => DEVOPS_TOOLS_SUMMARY.to_string(),
        "mikrotik_tools" => MIKROTIK_TOOLS_SUMMARY.to_string(),
        "devops_mcp" | "mikrotik_mcp" => {
            let (port, allow): (u16, &[&str]) = if name == "devops_mcp"
                { (8643, DEVOPS_TOOLS) } else { (8644, MIKROTIK_TOOLS) };
            let tool = args["tool"].as_str().unwrap_or("");
            if !allow.contains(&tool) {
                return format!("ERROR: tool '{tool}' not in allowlist {allow:?}");
            }
            let arguments = args.get("arguments").cloned().unwrap_or(json!({}));
            if !arguments.is_object() || arguments.to_string().len() > 20000 {
                return "ERROR: arguments harus object <=20000 chars".into();
            }
            lu_mcp_call(app, port, tool, arguments).await
        }
        other => format!("ERROR: unknown tool {other}"),
    }
}

/// Fallback: extract a tool call from plain text (models without native
/// tool-calling sometimes emit JSON like {"tool":"exec","arguments":{...}}).
fn parse_text_tool_call(content: &str) -> Option<(String, Value)> {
    let candidates: Vec<String> = {
        let mut v = vec![content.to_string()];
        if let Some(s) = content.split("<tool_call>").nth(1) {
            v.push(s.split("</tool_call>").next().unwrap_or("").to_string());
        }
        if let Some(s) = content.split("```json").nth(1) {
            v.push(s.split("```").next().unwrap_or("").to_string());
        }
        if let (Some(a), Some(b)) = (content.find('{'), content.rfind('}')) {
            if b > a { v.push(content[a..=b].to_string()); }
        }
        v
    };
    for cand in candidates {
        if let Ok(j) = serde_json::from_str::<Value>(cand.trim()) {
            let name = j["tool"].as_str().or_else(|| j["name"].as_str())
                .or_else(|| j.pointer("/function/name").and_then(|v| v.as_str()));
            if let Some(name) = name {
                if AGENT_TOOLS.contains(&name) {
                    let args = j.get("arguments").or_else(|| j.get("args"))
                        .or_else(|| j.pointer("/function/arguments"))
                        .cloned().unwrap_or(json!({}));
                    let args = if let Some(s) = args.as_str() {
                        serde_json::from_str(s).unwrap_or(json!({}))
                    } else { args };
                    return Some((name.to_string(), args));
                }
            }
        }
    }
    None
}

struct ModelReply {
    content: String,
    tool_calls: Vec<(String, Value, String)>, // name, args, id
    raw_assistant: Value,
}

async fn agent_model_call(app: &Arc<App>, model: &str, messages: &[Value], max_out: usize, modes: McpModes) -> Result<ModelReply, String> {
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(900)).build().unwrap();
    if model == BETEL_MODEL_ID || model == GLIMMER_MODEL_ID || model == QWEN_MODEL_ID {
        let kind = if model == BETEL_MODEL_ID {
            LlamaKind::Betelgeuse
        } else if model == GLIMMER_MODEL_ID {
            LlamaKind::Glimmer
        } else {
            LlamaKind::Qwensploit
        };
        auto_free_comfy(app).await;
        unload_other_models(app, "").await;
        kind.stop_others();
        ensure_llama(app, kind).await?;
        let req = match kind {
            LlamaKind::Betelgeuse => json!({"model": "qwen4-35b-a3b-abliterated",
                "messages": messages, "stream": false, "temperature": 0.3,
                "max_tokens": max_out, "tools": tool_schemas(modes), "tool_choice": "auto",
                "chat_template_kwargs": {"enable_thinking": false}}),
            LlamaKind::Glimmer | LlamaKind::Qwensploit => json!({
                "model": if kind == LlamaKind::Glimmer {
                    "muse-glimmer-1.5-30b-uncensored"
                } else {
                    "qwensploit-v2-27b-cybersecurity"
                },
                "messages": messages, "stream": false, "temperature": 0.3,
                "max_tokens": max_out, "tools": tool_schemas(modes), "tool_choice": "auto",
                "reasoning_effort": "low",
                "chat_template_kwargs": {"reasoning_effort": "low"}}),
        };
        let resp = client.post(format!("{}/v1/chat/completions", kind.url(app)))
            .json(&req).send().await.map_err(|e| format!("{}: {e}", kind.name()))?;
        let status = resp.status();
        let body: Value = resp.json().await
            .map_err(|e| format!("{} body: {e}", kind.name()))?;
        if !status.is_success() {
            return Err(format!("{} HTTP {status}: {}", kind.name(),
                truncate(&body.to_string(), 400)));
        }
        let msg = body.pointer("/choices/0/message").cloned().unwrap_or(json!({}));
        let content = msg["content"].as_str().unwrap_or("").to_string();
        let mut calls = Vec::new();
        if let Some(arr) = msg["tool_calls"].as_array() {
            for (idx, tc) in arr.iter().enumerate() {
                let name = tc.pointer("/function/name").and_then(|v| v.as_str()).unwrap_or("").to_string();
                let argstr = tc.pointer("/function/arguments").and_then(|v| v.as_str()).unwrap_or("{}");
                let args: Value = serde_json::from_str(argstr).unwrap_or(json!({}));
                let id = tc["id"].as_str().map(String::from).unwrap_or_else(|| format!("call_{idx}"));
                if !name.is_empty() { calls.push((name, args, id)); }
            }
        }
        Ok(ModelReply { content, tool_calls: calls, raw_assistant: msg })
    } else {
        stop_llama_backends();
        auto_free_comfy(app).await;
        unload_other_models(app, model).await;
        let req = json!({"model": model, "messages": messages, "stream": false,
            "tools": tool_schemas(modes), "keep_alive": "30m",
            "options": {"temperature": 0.3, "num_ctx": OLLAMA_AGENT_CTX, "num_predict": max_out}});
        let resp = client.post(format!("{}/api/chat", app.ollama))
            .json(&req).send().await.map_err(|e| format!("ollama: {e}"))?;
        let status = resp.status();
        let body: Value = resp.json().await.map_err(|e| format!("ollama body: {e}"))?;
        if !status.is_success() {
            return Err(format!("ollama HTTP {status}: {}", truncate(&body.to_string(), 400)));
        }
        let msg = body["message"].clone();
        let content = msg["content"].as_str().unwrap_or("").to_string();
        let mut calls = Vec::new();
        if let Some(arr) = msg["tool_calls"].as_array() {
            for (idx, tc) in arr.iter().enumerate() {
                let name = tc.pointer("/function/name").and_then(|v| v.as_str()).unwrap_or("").to_string();
                let args = tc.pointer("/function/arguments").cloned().unwrap_or(json!({}));
                let args = if let Some(s) = args.as_str() {
                    serde_json::from_str(s).unwrap_or(json!({}))
                } else { args };
                if !name.is_empty() { calls.push((name, args, format!("call_{idx}"))); }
            }
        }
        Ok(ModelReply { content, tool_calls: calls, raw_assistant: msg })
    }
}

async fn agent_run(State(app): State<Arc<App>>, Json(body): Json<Value>) -> Response {
    let task = body["task"].as_str().unwrap_or("").trim().to_string();
    if task.is_empty() {
        return err(StatusCode::BAD_REQUEST, "task kosong");
    }
    let model = body["model"].as_str().unwrap_or("qwen3-coder:30b").to_string();
    let max_steps = body["max_steps"].as_u64().unwrap_or(200).clamp(1, 2000);
    let auto_approve = body["auto_approve"].as_bool().unwrap_or(true);
    let engine = body["engine"].as_str().unwrap_or("native").to_string();
    let use_kali_mcp = body["use_kali_mcp"].as_bool().unwrap_or(true);
    let use_devops_mcp = body["use_devops_mcp"].as_bool().unwrap_or(true);
    let use_mikrotik_mcp = body["use_mikrotik_mcp"].as_bool().unwrap_or(true);
    let modes = McpModes { kali: use_kali_mcp, devops: use_devops_mcp, mikrotik: use_mikrotik_mcp };
    if engine == "hermes" && hermes_target(&model).is_none() {
        return err(StatusCode::BAD_REQUEST,
            "engine Hermes: model ini tidak didukung (butuh ctx >=64000 + tool-calling). \
             Yang didukung: Qwensploit, Qwen4 Betelgeuse, Muse Glimmer, qwen3-coder:30b, \
             qwen3-coder-abliterated, deepseek-heretic, qwen3.6:27b — atau pakai LU Native.");
    }
    let id = format!("agent-{}-{}", now_s(),
        SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_millis() % 100000);
    let run = Arc::new(AgentRun {
        inner: Mutex::new(AgentInner {
            id: id.clone(), task: task.clone(), model: model.clone(),
            auto_approve, max_steps, status: "running".into(), events: Vec::new(),
            final_answer: String::new(), created: now_s(), steps: 0,
            engine: engine.clone(), use_kali_mcp, use_devops_mcp, use_mikrotik_mcp,
        }),
        approval: Mutex::new(None),
        stop: AtomicBool::new(false),
        child_pid: Mutex::new(None),
        hermes: Mutex::new(None),
    });
    app.agent_runs.lock().unwrap().insert(id.clone(), run.clone());
    audit(&app, &id, "(session)", &json!({"task": truncate(&task, 300), "model": model,
        "auto_approve": auto_approve, "max_steps": max_steps, "engine": engine,
        "use_kali_mcp": use_kali_mcp, "use_devops_mcp": use_devops_mcp,
        "use_mikrotik_mcp": use_mikrotik_mcp, "tool_mode": modes.label()}), "start", "");
    let app2 = app.clone();
    let run2 = run.clone();
    if engine == "hermes" {
        tokio::spawn(async move { hermes_loop(app2, run2).await });
    } else {
        tokio::spawn(async move { agent_loop(app2, run2).await });
    }
    Json(json!({"id": id, "status": "running", "engine": engine,
        "use_kali_mcp": use_kali_mcp, "use_devops_mcp": use_devops_mcp,
        "use_mikrotik_mcp": use_mikrotik_mcp})).into_response()
}


// ---- Hermes engine (NousResearch/hermes-agent, isolated container) ----
// Container lu-hermes, gateway API server on 127.0.0.1:8642 only,
// bearer key in /opt/lu-hermes/api-key.txt (never printed). Local
// models only: Qwensploit ctx65536 no-vision service on 8194, or
// Ollama qwen3-coder:30b. Approval requests surface through the
// same bottom approval bar via POST /v1/runs/{id}/approval.
fn hermes_api_key() -> String {
    std::fs::read_to_string("/opt/lu-hermes/api-key.txt")
        .map(|s| s.trim().to_string()).unwrap_or_default()
}

async fn hermes_status(app: &App) -> Value {
    let health = app.client.get("http://127.0.0.1:8642/health")
        .timeout(std::time::Duration::from_secs(3)).send().await
        .map(|r| r.status().is_success()).unwrap_or(false);
    let mut skills = 0usize;
    let mut cron_jobs = 0usize;
    if health {
        let key = hermes_api_key();
        if let Ok(r) = app.client.get("http://127.0.0.1:8642/v1/skills")
            .bearer_auth(&key).timeout(std::time::Duration::from_secs(5)).send().await {
            if let Ok(v) = r.json::<Value>().await {
                skills = v["data"].as_array().map(|a| a.len())
                    .or_else(|| v["skills"].as_array().map(|a| a.len())).unwrap_or(0);
            }
        }
        if let Ok(r) = app.client.get("http://127.0.0.1:8642/api/jobs")
            .bearer_auth(&key).timeout(std::time::Duration::from_secs(5)).send().await {
            if let Ok(v) = r.json::<Value>().await {
                cron_jobs = v["jobs"].as_array().map(|a| a.len())
                    .or_else(|| v.as_array().map(|a| a.len())).unwrap_or(0);
            }
        }
    }
    let container = std::process::Command::new("docker")
        .args(["ps", "--filter", "name=lu-hermes", "--format", "{{.Status}}"])
        .output().map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .unwrap_or_default();
    json!({"container": "lu-hermes", "running": health, "api": "127.0.0.1:8642",
        "commit": "091e37da", "skills": skills, "cron_jobs": cron_jobs,
        "container_status": container,
        "models": ["Qwensploit (ctx 65536, no vision)",
                   "Qwen4-35B Betelgeuse (ctx 65536)",
                   "Muse Glimmer (ctx 65536, no vision, eksperimental: pilihan tool MCP lemah)",
                   "qwen3-coder:30b (Ollama lu-hermes, ctx 65536)",
                   "qwen3-coder-abliterated (Ollama lu-hermes, ctx 65536)",
                   "deepseek-heretic (Ollama lu-hermes, ctx 65536)",
                   "qwen3.6:27b (Ollama lu-hermes, ctx 65536)"],
        "unsupported": "qwen3-14b/qwen3:8b (ctx 40960), dolphin3 (32768, no tools), \
                        qwen2.5vl (no tools), qwen2.5-coder (32768) — pakai LU Native",
        "memory": "/opt/lu-hermes/data/memories/{MEMORY,USER}.md",
        "gateway_messaging": "off (not configured)"})
}

fn hermes_mcp_instructions(modes: McpModes) -> String {
    let mut s = String::from("Server MCP yang aktif SUDAH enabled di konfigurasi — JANGAN panggil manage_connections, jangan enable/install/authorize MCP server apa pun. Tool MCP adalah tool deferred; bila belum terlihat pakai tool_search lalu tool_call dengan nama persisnya, contoh tool_call name=\"mcp__devops_readonly__docker_list\" arguments={} — salin nama itu apa adanya termasuk semua underscore, jangan mengetik ulang dari ingatan. ");
    if modes.kali { s.push_str("Kali: mcp__kali_readonly__* (server_health, nmap_scan, gobuster_scan, dirb_scan, nikto_scan, wpscan_analyze, enum4linux_scan) + mcp__kali_intrusive__* (sqlmap_scan, metasploit_run, hydra_attack, john_crack, execute_command, selalu approval). Security in-scope: skill security-scope-and-rules + kali-mcp-usage, mulai server_health. "); }
    else { s.push_str("Kali MCP MATI sesi ini: jangan coba tool kali-*/server_health/nmap_scan, panggilan ditolak proxy. "); }
    if modes.devops { s.push_str("DevOps: mcp__devops_readonly__* (docker_list, docker_inspect, docker_logs, docker_stats, docker_images, docker_networks, docker_volumes, service_status, service_journal, listening_ports, disk_usage, http_check, dns_check, ssl_check, ssl_local_certs, webserver_status, webserver_error_log) + mcp__devops_write__* (docker_restart, docker_start, docker_stop, service_restart, service_reload, webserver_reload, selalu approval). Baca skill devops-mcp-usage. "); }
    else { s.push_str("DevOps MCP MATI sesi ini: jangan coba tool devops, panggilan ditolak proxy. "); }
    if modes.mikrotik { s.push_str("MikroTik: mcp__mikrotik_readonly__* (device_list, system_resource, interfaces, ip_addresses, routes, bgp_sessions, firewall_filter, firewall_nat, dhcp_leases, neighbors, router_logs, ping_from_router, wireless_registrations, queues) + mcp__mikrotik_write__* (interface_set_disabled, firewall_rule_set_disabled, address_list_add, address_list_remove, selalu approval). Baca skill mikrotik-mcp-usage, device_list dulu. "); }
    else { s.push_str("MikroTik MCP MATI sesi ini: jangan coba tool mikrotik, panggilan ditolak proxy. "); }
    if !modes.kali && !modes.devops && !modes.mikrotik {
        s.push_str("Mode Agent langsung (tanpa MCP): kerjakan sendiri terminal/file/web/memory/skills. ");
    }
    s.push_str("Hanya target milik the operator/eksplisit in-scope, read-only dulu, scanner/login via terminal selalu approval. ");
    s.push_str("ANTI-REPETISI: reasoning singkat, jangan mengulang kalimat/langkah/tool yang sama, jangan menulis ulang isi skill; bertindak lalu jawab final ringkas Bahasa Indonesia.");
    s
}
async fn mikrotik_admin(app: &App, method: &str, path: &str, body: Option<Value>) -> Response {
    let url = format!("http://127.0.0.1:8644{path}");
    let mut req = match method {
        "GET" => app.client.get(&url), "POST" => app.client.post(&url),
        "DELETE" => app.client.delete(&url), _ => app.client.get(&url),
    }.bearer_auth(lu_mcp_token());
    if let Some(b) = body { req = req.json(&b); }
    match req.send().await {
        Ok(r) => {
            let st = r.status();
            let v: Value = r.json().await.unwrap_or(json!({"error": "respons MCP tidak valid"}));
            (st, Json(v)).into_response()
        }
        Err(e) => err(StatusCode::BAD_GATEWAY,
            &format!("MCP MikroTik 127.0.0.1:8644 tidak terjangkau: {e}")),
    }
}
async fn mikrotik_devices(State(app): State<Arc<App>>) -> Response {
    mikrotik_admin(&app, "GET", "/admin/devices", None).await
}
async fn mikrotik_device_upsert(State(app): State<Arc<App>>, Json(b): Json<Value>) -> Response {
    mikrotik_admin(&app, "POST", "/admin/devices", Some(b)).await
}
async fn mikrotik_device_delete(State(app): State<Arc<App>>, Path(name): Path<String>) -> Response {
    mikrotik_admin(&app, "DELETE", &format!("/admin/devices/{}", sanitize(&name)), None).await
}
async fn mikrotik_device_test(State(app): State<Arc<App>>, Path(name): Path<String>) -> Response {
    mikrotik_admin(&app, "POST", &format!("/admin/devices/{}/test", sanitize(&name)), None).await
}
async fn hermes_loop(app: Arc<App>, run: Arc<AgentRun>) {
    let (id, task, model, auto_approve, max_steps, modes) = {
        let inner = run.inner.lock().unwrap();
        (inner.id.clone(), inner.task.clone(), inner.model.clone(),
         inner.auto_approve, inner.max_steps,
         McpModes { kali: inner.use_kali_mcp, devops: inner.use_devops_mcp,
                    mikrotik: inner.use_mikrotik_mcp })
    };
    // Serialize Hermes runs: the Kali proxy deny-flag below is global
    // to the container, so mode state must not race between runs.
    let _hermes_guard = app.hermes_lock.lock().await;
    // Agent-langsung: deny Kali at the MCP proxy for this whole run
    // (tools/list empty + tools/call rejected). Flag lives in the
    // Hermes data dir mounted at /opt/data in the container.
    let deny_flags = [
        (std::path::Path::new("/opt/lu-hermes/data/.kali_mcp_disabled"), modes.kali),
        (std::path::Path::new("/opt/lu-hermes/data/.devops_mcp_disabled"), modes.devops),
        (std::path::Path::new("/opt/lu-hermes/data/.mikrotik_mcp_disabled"), modes.mikrotik),
    ];
    for (flag, on) in &deny_flags {
        if *on { let _ = std::fs::remove_file(flag); }
        else { let _ = std::fs::write(flag, format!("mcp-off session {id}\n")); }
    }
    let kali_deny_flag = deny_flags[0].0;
    let (provider, hermes_model, llama_svc) = hermes_target(&model)
        .unwrap_or(("ollama-lu", "lu-hermes:qwen3-coder-30b", None));
    agent_event(&app, &run, json!({"ts": now_s(), "type": "status",
        "text": format!("Hermes engine started · model {hermes_model} via {provider} · max {max_steps} steps · {} · mode {}",
            if auto_approve { "AUTO-APPROVE ON (intrusive still approval)" } else { "approval mode" },
            modes.label())}));
    let mut final_answer = String::new();
    let mut status = "done";
    let mut tools_used: Vec<String> = Vec::new();
    // VRAM lifecycle: exactly one heavy backend at a time.
    auto_free_comfy(&app).await;
    if let Some((svc, port)) = llama_svc {
        unload_other_models(&app, "").await;
        stop_llama_backends();
        // Dedicated ctx-65536 no-vision Hermes variant of this model.
        let healthy = app.client.get(format!("http://127.0.0.1:{port}/health"))
            .timeout(std::time::Duration::from_secs(3)).send().await
            .map(|r| r.status().is_success()).unwrap_or(false);
        if !healthy {
            let _ = std::process::Command::new("systemctl")
                .args(["start", svc]).status();
            let mut ok = false;
            for _ in 0..240 {
                tokio::time::sleep(std::time::Duration::from_secs(2)).await;
                if app.client.get(format!("http://127.0.0.1:{port}/health"))
                    .timeout(std::time::Duration::from_secs(3)).send().await
                    .map(|r| r.status().is_success()).unwrap_or(false) { ok = true; break; }
                if !service_active(svc) { break; }
            }
            if !ok {
                status = "error";
                final_answer = format!("{svc} (127.0.0.1:{port}) tidak ready — cek journalctl -u {svc}");
            }
        }
    } else {
        // Ollama derived lu-hermes:* model: free the llama backends and
        // any other Ollama model so this one gets the whole GPU.
        stop_llama_backends();
        unload_other_models(&app, hermes_model).await;
    }
    let key = hermes_api_key();
    // Repetition retry: at most one automatic retry with a shorter,
    // anti-repetition instruction, and only when no intrusive/write
    // tool already executed in the failed attempt.
    let mut attempt = 0u32;
    'hermes_attempt: loop {
    let mut run_id = String::new();
    let mut repetition_failed = false;
    if status == "done" {
        let resp = app.client.post("http://127.0.0.1:8642/v1/runs")
            .bearer_auth(&key)
            .header("Idempotency-Key", &format!("{id}-{attempt}"))
            .json(&json!({"input": if attempt == 0 { task.clone() } else {
                    format!("{task}\n\n[Retry otomatis: respons sebelumnya terpotong karena repetition loop. Kerjakan langsung, reasoning sangat singkat, jangan ulangi kalimat/langkah/tool, jawaban final ringkas.]")
                },
                "session_id": if attempt == 0 { id.clone() } else { format!("{id}-retry1") },
                "model": hermes_model, "provider": provider,
                "instructions": hermes_mcp_instructions(modes)}))
            .send().await;
        match resp {
            Ok(r) => {
                let st = r.status();
                let body: Value = r.json().await.unwrap_or(json!({}));
                if st.is_success() {
                    run_id = body["run_id"].as_str().unwrap_or("").to_string();
                    *run.hermes.lock().unwrap() = Some(HermesState {
                        run_id: run_id.clone(), pending: None });
                    agent_event(&app, &run, json!({"ts": now_s(), "type": "status",
                        "text": format!("Hermes run {run_id} admitted")}));
                } else {
                    status = "error";
                    final_answer = format!("Hermes API HTTP {st}: {}", truncate(&body.to_string(), 400));
                }
            }
            Err(e) => {
                status = "error";
                final_answer = format!("Hermes API tidak terjangkau (container lu-hermes jalan?): {e}");
            }
        }
    }
    if !run_id.is_empty() {
        // SSE event stream -> trace events (tool progress, approvals).
        let app_ev = app.clone();
        let run_ev = run.clone();
        let rid_ev = run_id.clone();
        let key_ev = key.clone();
        let ev_task = tokio::spawn(async move {
            let client = reqwest::Client::builder()
                .timeout(std::time::Duration::from_secs(3600)).build().unwrap();
            if let Ok(resp) = client.get(format!("http://127.0.0.1:8642/v1/runs/{rid_ev}/events"))
                .bearer_auth(&key_ev).send().await {
                let mut stream = resp.bytes_stream();
                let mut buf = String::new();
                let mut step = 0u64;
                while let Some(chunk) = stream.next().await {
                    let Ok(chunk) = chunk else { break };
                    buf.push_str(&String::from_utf8_lossy(&chunk));
                    while let Some(pos) = buf.find('\n') {
                        let line: String = buf.drain(..=pos).collect();
                        let line = line.trim();
                        let Some(data) = line.strip_prefix("data:") else { continue };
                        let Ok(ev) = serde_json::from_str::<Value>(data.trim()) else { continue };
                        let kind = ev["event"].as_str().or_else(|| ev["type"].as_str()).unwrap_or("");
                        match kind {
                            "tool.started" => {
                                step += 1;
                                run_ev.inner.lock().unwrap().steps = step;
                                agent_event(&app_ev, &run_ev, json!({"ts": now_s(),
                                    "type": "tool_call", "step": step,
                                    "tool": ev["tool"].as_str().unwrap_or("tool"),
                                    "args": {"preview": truncate(ev["preview"].as_str().unwrap_or(""), 500)}}));
                            }
                            "tool.completed" => {
                                agent_event(&app_ev, &run_ev, json!({"ts": now_s(),
                                    "type": "tool_result", "step": step,
                                    "tool": ev["tool"].as_str().unwrap_or("tool"),
                                    "decision": if ev["error"].as_bool().unwrap_or(false) { "error" } else { "done" },
                                    "text": truncate(ev["preview"].as_str().unwrap_or(""), 3000)}));
                            }
                            "message.interim" => {
                                let text = ev["text"].as_str().unwrap_or("");
                                if !text.trim().is_empty() {
                                    agent_event(&app_ev, &run_ev, json!({"ts": now_s(),
                                        "type": "thinking", "step": step,
                                        "text": truncate(text, 2000)}));
                                }
                            }
                            "approval.request" => {
                                agent_event(&app_ev, &run_ev, json!({"ts": now_s(),
                                    "type": "status",
                                    "text": "Hermes meminta approval — tombol di bar paling bawah"}));
                            }
                            "subagent.start" | "subagent.complete" => {
                                agent_event(&app_ev, &run_ev, json!({"ts": now_s(),
                                    "type": "status",
                                    "text": format!("{kind}: {}", truncate(&ev.to_string(), 300))}));
                            }
                            _ => {}
                        }
                    }
                }
            }
        });
        // Poll run status; surface pending approval to the bottom bar.
        let mut seen_prompt = String::new();
        loop {
            if run.stop.load(Ordering::SeqCst) {
                status = "stopped";
                final_answer = "Stopped by user.".into();
                break;
            }
            if run.inner.lock().unwrap().steps > max_steps {
                let _ = app.client.post(format!("http://127.0.0.1:8642/v1/runs/{run_id}/stop"))
                    .bearer_auth(&key).timeout(std::time::Duration::from_secs(10))
                    .send().await;
                status = "stopped";
                final_answer = format!("Reached max steps ({max_steps}) before finishing. Last state is in the trace above.");
                break;
            }
            tokio::time::sleep(std::time::Duration::from_secs(2)).await;
            let resp = app.client.get(format!("http://127.0.0.1:8642/v1/runs/{run_id}"))
                .bearer_auth(&key).timeout(std::time::Duration::from_secs(15))
                .send().await;
            let Ok(resp) = resp else { continue };
            let Ok(body) = resp.json::<Value>().await else { continue };
            if let Some(controls) = body["pending_controls"].as_array() {
                if let Some(c) = controls.first() {
                    let prompt_id = c["prompt_id"].as_str()
                        .or_else(|| c["request_id"].as_str()).unwrap_or("").to_string();
                    let generation = c["execution_generation"].as_i64().unwrap_or(0);
                    if !prompt_id.is_empty() && prompt_id != seen_prompt {
                        seen_prompt = prompt_id.clone();
                        if let Some(hs) = run.hermes.lock().unwrap().as_mut() {
                            hs.pending = Some((prompt_id, generation));
                        }
                        agent_set_status(&run, "waiting_approval");
                        agent_event(&app, &run, json!({"ts": now_s(),
                            "type": "approval", "tool": "hermes",
                            "args": {"detail": truncate(&c.to_string(), 800)}}));
                    }
                }
            }
            match body["status"].as_str().unwrap_or("") {
                "completed" => {
                    final_answer = body["output"].as_str().unwrap_or("").to_string();
                    if final_answer.contains("Repetition Detected") {
                        repetition_failed = true;
                        status = "error";
                        final_answer = "Model masuk repetition loop dan stream dihentikan Hermes.".into();
                        break;
                    }
                    if final_answer.is_empty() {
                        final_answer = "(Hermes selesai tanpa output teks)".into();
                    }
                    break;
                }
                "failed" | "interrupted" => {
                    let output = body["output"].as_str().unwrap_or("");
                    if output.contains("Repetition Detected") || output.contains("repetition loop") {
                        repetition_failed = true;
                        status = "error";
                        final_answer = "Model masuk repetition loop dan stream dihentikan Hermes.".into();
                    } else {
                        status = "error";
                        let detail = if !output.trim().is_empty() { output.trim().to_string() }
                            else { body["error"].as_str().unwrap_or("tanpa detail").to_string() };
                        final_answer = format!("Hermes run gagal: {}", truncate(&detail, 600));
                    }
                    break;
                }
                "cancelled" => {
                    status = "stopped";
                    final_answer = "Hermes run cancelled.".into();
                    break;
                }
                _ => {}
            }
        }
        ev_task.abort();
        // Collect tool names for the daily log from trace events.
        tools_used = run.inner.lock().unwrap().events.iter()
            .filter(|e| e["type"] == "tool_call")
            .filter_map(|e| e["tool"].as_str().map(|t| t.to_string()))
            .collect();
    }
    if repetition_failed && attempt == 0 {
        let intrusive_ran = tools_used.iter().any(|t| {
            ["sqlmap", "metasploit", "hydra", "john", "execute_command",
             "docker_restart", "docker_start", "docker_stop",
             "service_restart", "service_reload", "webserver_reload",
             "set_disabled", "address_list_add", "address_list_remove"]
                .iter().any(|k| t.contains(k))
        });
        if !intrusive_ran {
            attempt += 1;
            status = "done";
            agent_event(&app, &run, json!({"ts": now_s(), "type": "status",
                "text": "⚠ Repetition loop terdeteksi — retry otomatis 1x dengan instruksi anti-repetisi (tool intrusif belum ada yang jalan)"}));
            continue 'hermes_attempt;
        }
        final_answer = "Model masuk repetition loop dan stream dihentikan Hermes. Retry otomatis tidak dilakukan karena tool intrusif/write sudah sempat jalan — periksa trace, lalu run ulang manual bila perlu, atau ganti model Hermes lain.".into();
    } else if repetition_failed {
        final_answer = "Model masuk repetition loop lagi pada retry dan stream dihentikan Hermes. Coba run ulang dengan tugas lebih singkat, atau ganti model Hermes lain.".into();
    }
    break 'hermes_attempt;
    } // hermes_attempt loop
    {
        let mut inner = run.inner.lock().unwrap();
        inner.status = status.to_string();
        inner.final_answer = final_answer.clone();
    }
    agent_event(&app, &run, json!({"ts": now_s(), "type": "final", "text": final_answer}));
    // Restore MCP availability for the next run, whatever happened.
    for (flag, _) in &deny_flags { let _ = std::fs::remove_file(flag); }
    let _ = kali_deny_flag;
    audit(&app, &id, "(session)", &json!({"engine": "hermes",
        "use_kali_mcp": modes.kali, "use_devops_mcp": modes.devops,
        "use_mikrotik_mcp": modes.mikrotik}), status,
          &truncate(&final_answer, 300));
    let steps_done = run.inner.lock().unwrap().steps;
    append_daily_log(&app, &id, &task, &format!("hermes:{hermes_model}"),
                     status, steps_done, &tools_used, &final_answer);
}

async fn agent_loop(app: Arc<App>, run: Arc<AgentRun>) {
    let (id, task, model, auto_approve, max_steps, modes) = {
        let inner = run.inner.lock().unwrap();
        (inner.id.clone(), inner.task.clone(), inner.model.clone(),
         inner.auto_approve, inner.max_steps,
         McpModes { kali: inner.use_kali_mcp, devops: inner.use_devops_mcp,
                    mikrotik: inner.use_mikrotik_mcp })
    };
    let (ctx_tokens, reserve_out) = agent_ctx_budget(&model);
    agent_event(&app, &run, json!({"ts": now_s(), "type": "status",
        "text": format!("Agent started · model {model} · ctx {ctx_tokens} (reserve {reserve_out} output) · max {max_steps} steps · {} · mode {}",
            if auto_approve { "AUTO-APPROVE ON" } else { "approval mode" },
            modes.label())}));
    let skills = agent_skill_names(&app);
    let skills = if skills.is_empty() { "(none yet)".to_string() } else { skills.join(", ") };
    let (brain, brain_loaded) = assemble_brain_prompt(&app, ctx_tokens);
    let brain_total: usize = brain_loaded.iter().map(|(_, n, _)| n).sum();
    agent_event(&app, &run, json!({"ts": now_s(), "type": "brain",
        "text": format!("brain loaded ({} char, ctx {ctx_tokens}): {}",
            brain_total,
            brain_loaded.iter().map(|(f, n, t)| format!("{f} {n}/{t}"))
                .collect::<Vec<_>>().join(" · "))}));
    let mut security_rules = String::from(
        "- Only test targets the operator owns or explicitly put in scope; read-only first. Scanner/brute-force/login attempts via exec ALWAYS need human approval. Context is limited: older tool results may be auto-compacted — do not repeat finished steps.");
    if modes.kali { security_rules.push_str(" Security tasks: FIRST skill_read security-scope-and-rules and kali-mcp-usage, then kali_mcp server_health; nmap scan_type is a flag like -sV; intrusive Kali tools always approval."); }
    if modes.devops { security_rules.push_str(" DevOps tasks (docker/systemd/ssl/webserver): skill_read devops-mcp-usage, use devops_mcp read tools first; write tools always approval."); }
    if modes.mikrotik { security_rules.push_str(" MikroTik tasks: skill_read mikrotik-mcp-usage, mikrotik_mcp device_list first; write tools always approval."); }
    if !modes.kali && !modes.devops && !modes.mikrotik { security_rules.push_str(" Mode Agent langsung (tanpa MCP): semua MCP dimatikan sesi ini; kerjakan sendiri exec/file/web/memory/skills."); }
    let system = format!(
        "You are LU Agent, an autonomous AI agent running on a Linux server (your-server) \
         with real tools and persistent brain files loaded below (SOUL/AGENTS/USER/\
         TOOLS/MEMORY/daily log). Follow them. Work step by step: think briefly, \
         call ONE tool at a time, observe the result, continue until the task is \
         fully done, then give a final answer in Bahasa Indonesia to the operator \
         summarizing what changed, what is verified (evidence), and what is not yet.\n\
         Rules:\n\
         - Agent workspace: {} (exec runs there; write_file only inside it; brain files via brain_read/brain_write, never write_file/exec).\n\
         - Verify your work with tools before claiming success (read back files, check exit codes); regression-check related existing features.\n\
         - If a tool fails, read the error and adapt; do not repeat the same failing call.\n\
         - Memory: brain excerpt below is already loaded. Older detail: memory_search first. Save notes with memory_write (durable=true for long-term facts/preferences/decisions). Never store secrets.\n\
         - Saved procedure skills: {}. Use skill_read before repeating a known procedure; after solving a reusable task, save the procedure with skill_write.\n\
         - Some actions need user approval; if rejected, do not retry the same action, find another way or finish. SOUL/AGENTS/IDENTITY brain_write always needs approval.\n\
         {security_rules}\n\

         - Waktu WIB (Asia/Jakarta). Hari ini {}.\n\
         ===== BRAIN FILES (excerpt, cap per ctx) ====={}",
        app.agent_workspace.display(), skills, wib_today(), brain);
    let mut messages: Vec<Value> = vec![
        json!({"role": "system", "content": system}),
        json!({"role": "user", "content": task}),
    ];
    let mut final_answer = String::new();
    let mut status = "done";
    let mut tools_used: Vec<String> = Vec::new();
    let mut last_call_sig = String::new();
    let mut same_call_count = 0u32;
    for step in 1..=max_steps {
        if run.stop.load(Ordering::SeqCst) {
            status = "stopped";
            final_answer = "Stopped by user.".into();
            break;
        }
        run.inner.lock().unwrap().steps = step;
        // Context budget: compact before the call if the estimate
        // exceeds ctx - reserve; on backend exceed_context_size,
        // compact aggressively and retry up to 2 times.
        if let Some((before, after)) = compact_messages(&mut messages, ctx_tokens, reserve_out, false, modes) {
            agent_event(&app, &run, json!({"ts": now_s(), "type": "compaction", "step": step,
                "text": format!("context compacted {before}->{after} est tokens (ctx {ctx_tokens}, reserve {reserve_out})")}));
        }
        let mut reply_opt: Option<ModelReply> = None;
        let mut last_err = String::new();
        for attempt in 0..=2 {
            match agent_model_call(&app, &model, &messages, reserve_out, modes).await {
                Ok(r) => { reply_opt = Some(r); break; }
                Err(e) => {
                    let is_exceed = e.contains("exceed_context_size")
                        || e.contains("exceeds the available context")
                        || e.contains("context length")
                        || e.contains("exceeds the context");
                    last_err = e;
                    if is_exceed && attempt < 2 {
                        match compact_messages(&mut messages, ctx_tokens, reserve_out, true, modes) {
                            Some((before, after)) => {
                                agent_event(&app, &run, json!({"ts": now_s(), "type": "compaction", "step": step,
                                    "text": format!("context compacted {before}->{after} est tokens after exceed_context_size (retry {}/2, ctx {ctx_tokens})", attempt + 1)}));
                                continue;
                            }
                            None => break,
                        }
                    }
                    break;
                }
            }
        }
        let reply = match reply_opt {
            Some(r) => r,
            None => {
                agent_event(&app, &run, json!({"ts": now_s(), "type": "error", "text": last_err.clone()}));
                status = "error";
                final_answer = format!("Model call failed: {last_err}");
                break;
            }
        };
        let mut calls = reply.tool_calls.clone();
        if calls.is_empty() {
            if let Some((name, args)) = parse_text_tool_call(&reply.content) {
                calls.push((name, args, "call_text".into()));
            }
        }
        if calls.is_empty() {
            if !reply.content.trim().is_empty() {
                agent_event(&app, &run, json!({"ts": now_s(), "type": "thinking",
                    "step": step, "text": truncate(&reply.content, 2000)}));
            }
            final_answer = reply.content.clone();
            break;
        }
        if !reply.content.trim().is_empty() {
            agent_event(&app, &run, json!({"ts": now_s(), "type": "thinking",
                "step": step, "text": truncate(&reply.content, 2000)}));
        }
        // Append assistant message (provider-shaped) then tool results.
        let mut assistant_msg = reply.raw_assistant.clone();
        if assistant_msg.get("role").is_none() {
            assistant_msg["role"] = json!("assistant");
        }
        if model != BETEL_MODEL_ID && model != GLIMMER_MODEL_ID && model != QWEN_MODEL_ID && assistant_msg.get("tool_calls").is_none() {
            assistant_msg["tool_calls"] = json!(calls.iter().map(|(n, a, _)| {
                json!({"function": {"name": n, "arguments": a}})
            }).collect::<Vec<_>>());
        }
        messages.push(assistant_msg);
        let mut rejected_any = false;
        for (name, args, call_id) in &calls {
            if run.stop.load(Ordering::SeqCst) {
                status = "stopped";
                break;
            }
            tools_used.push(name.clone());
            agent_event(&app, &run, json!({"ts": now_s(), "type": "tool_call", "step": step,
                "tool": name, "args": args}));
            {
                let sig = format!("{name}:{args}");
                if sig == last_call_sig { same_call_count += 1; }
                else { last_call_sig = sig; same_call_count = 1; }
                if same_call_count == 5 {
                    agent_event(&app, &run, json!({"ts": now_s(), "type": "status",
                        "text": format!("Peringatan loop: tool-call identik {name} berulang {same_call_count}x berturut-turut. Run tidak dipotong di bawah max steps pilihan user; tekan Stop bila perlu.")}));
                }
            }
            // Hard blocklist check before approval so it can never be approved.
            let pre_block = if (matches!(name.as_str(), "kali_mcp"|"kali_tools") && !modes.kali)
                || (matches!(name.as_str(), "devops_mcp"|"devops_tools") && !modes.devops)
                || (matches!(name.as_str(), "mikrotik_mcp"|"mikrotik_tools") && !modes.mikrotik) {
                Some(format!("MCP untuk {name} dimatikan sesi ini (toggle MCP); kerjakan sendiri dengan exec/file/web/memory/skills"))
            } else if name == "exec" {
                blocked_reason(args["command"].as_str().unwrap_or(""))
            } else if name == "kali_mcp" {
                let tool = args["tool"].as_str().unwrap_or("");
                let argstr = args["arguments"].to_string().to_lowercase();
                if !KALI_TOOLS.contains(&tool) {
                    Some(format!("kali tool '{tool}' not in allowlist"))
                } else if ["lu-web-token", "/.ssh/", "id_rsa", "id_ed25519", "/etc/shadow", "authorized_keys"]
                    .iter().any(|p| argstr.contains(p)) {
                    Some("secret pattern in kali arguments".into())
                } else if tool == "execute_command" {
                    blocked_reason(args["arguments"]["command"].as_str().unwrap_or(""))
                } else { None }
            } else if name == "read_file" || name == "list_dir" {
                if secret_path(args["path"].as_str().unwrap_or("")) {
                    Some("secret path".into())
                } else { None }
            } else if name == "brain_write" {
                let file = args["file"].as_str().unwrap_or("");
                if brain_path(&app, file).is_none() {
                    Some(format!("file brain '{file}' tidak di allowlist"))
                } else if let Some(r) = secret_content_reason(args["content"].as_str().unwrap_or("")) {
                    Some(r)
                } else { None }
            } else if name == "write_file" {
                // Brain files must go through brain_write (approval +
                // secret check + backup), never plain write_file.
                let p = args["path"].as_str().unwrap_or("").trim_start_matches("./");
                if brain_path(&app, p).is_some() {
                    Some(format!("{p} adalah file brain — pakai brain_write"))
                } else if let Some(r) = secret_content_reason(args["content"].as_str().unwrap_or("")) {
                    Some(r)
                } else { None }
            } else if name == "memory_write" || name == "skill_write" {
                secret_content_reason(args["note"].as_str()
                    .unwrap_or_else(|| args["content"].as_str().unwrap_or("")))
            } else { None };
            let kali_intrusive = name == "kali_mcp"
                && KALI_INTRUSIVE.contains(&args["tool"].as_str().unwrap_or(""));
            let mcp_write = (name == "devops_mcp"
                    && DEVOPS_WRITE.contains(&args["tool"].as_str().unwrap_or("")))
                || (name == "mikrotik_mcp"
                    && MIKROTIK_WRITE.contains(&args["tool"].as_str().unwrap_or("")));
            // Close the exec bypass: scanner/login patterns via exec
            // always need human approval, same as intrusive kali_mcp.
            let exec_intrusive = if name == "exec" {
                let cmd = args["command"].as_str().unwrap_or("");
                let lower = cmd.to_lowercase();
                // Writing protected brain files via shell bypasses the
                // brain_write approval gate — classify like intrusive.
                let brain_shell_write = BRAIN_PROTECTED.iter()
                    .any(|f| lower.contains(&f.to_lowercase()))
                    && [">", "tee ", "sed -i", "cp ", "mv ", "dd ", "install "]
                        .iter().any(|w| lower.contains(w));
                if brain_shell_write {
                    Some("exec menulis file brain terproteksi (SOUL/AGENTS/IDENTITY) — pakai brain_write".into())
                } else {
                    exec_intrusive_reason(cmd)
                }
            } else { None };
            let brain_protected = name == "brain_write"
                && brain_is_protected(args["file"].as_str().unwrap_or(""));
            let needs_approval = kali_intrusive || mcp_write || exec_intrusive.is_some()
                || brain_protected
                || (matches!(name.as_str(), "exec" | "write_file" | "skill_write" | "memory_write" | "brain_write" | "kali_mcp")
                    && !auto_approve);
            let approval_reason = if mcp_write {
                format!("write tool {} {} — selalu approval manusia", name,
                    args["tool"].as_str().unwrap_or(""))
            } else if kali_intrusive {
                format!("intrusive kali tool {}", args["tool"].as_str().unwrap_or(""))
            } else if brain_protected {
                format!("brain_write file terproteksi {} — selalu approval manusia",
                    args["file"].as_str().unwrap_or(""))
            } else if let Some(r) = &exec_intrusive {
                r.clone()
            } else {
                "approval mode".to_string()
            };
            let mut decision = "auto";
            let result = if let Some(reason) = pre_block {
                decision = "blocked";
                format!("BLOCKED: {reason}. Hard-blocked, cannot be approved.")
            } else if needs_approval {
                agent_set_status(&run, "waiting_approval");
                agent_event(&app, &run, json!({"ts": now_s(), "type": "approval", "step": step,
                    "tool": name, "args": args,
                    "text": format!("Waiting approval for {name}: {approval_reason}")}));
                let (tx, rx) = tokio::sync::oneshot::channel::<bool>();
                *run.approval.lock().unwrap() = Some(tx);
                let approved = rx.await.unwrap_or(false);
                agent_set_status(&run, "running");
                if run.stop.load(Ordering::SeqCst) {
                    decision = "stopped";
                    status = "stopped";
                    "stopped by user".to_string()
                } else if approved {
                    decision = if brain_protected { "approved-brain-protected" }
                        else if exec_intrusive.is_some() { "approved-intrusive-exec" }
                        else if mcp_write { "approved-mcp-write" }
                        else if kali_intrusive { "approved-intrusive-kali" }
                        else { "approved" };
                    run_tool(&app, &run, name, args).await
                } else {
                    decision = if brain_protected { "rejected-brain-protected" }
                        else if exec_intrusive.is_some() { "rejected-intrusive-exec" }
                        else if mcp_write { "rejected-mcp-write" }
                        else if kali_intrusive { "rejected-intrusive-kali" }
                        else { "rejected" };
                    rejected_any = true;
                    "REJECTED by user. Do not retry this action; find another way or finish.".to_string()
                }
            } else {
                if matches!(name.as_str(), "exec" | "write_file" | "kali_mcp") {
                    decision = "auto-approved";
                }
                run_tool(&app, &run, name, args).await
            };
            audit(&app, &id, name, args, decision, &result);
            agent_event(&app, &run, json!({"ts": now_s(), "type": "tool_result", "step": step,
                "tool": name, "decision": decision, "text": truncate(&result, 3000)}));
            if model == BETEL_MODEL_ID || model == GLIMMER_MODEL_ID || model == QWEN_MODEL_ID {
                // OpenAI shape; Muse template requires "name" on tool
                // messages (500 "tool message has no name" without it).
                messages.push(json!({"role": "tool", "tool_call_id": call_id,
                    "name": name, "content": truncate_head_tail(&result, 4000)}));
            } else {
                messages.push(json!({"role": "tool", "tool_name": name,
                    "content": truncate_head_tail(&result, 4000)}));
            }
            if status == "stopped" {
                break;
            }
        }
        let _ = rejected_any;
        if status == "stopped" {
            final_answer = "Stopped by user.".into();
            break;
        }
        if step == max_steps {
            final_answer = format!("Reached max steps ({max_steps}) before finishing. Last state is in the trace above.");
            status = "done";
        }
    }
    {
        let mut inner = run.inner.lock().unwrap();
        inner.status = status.to_string();
        inner.final_answer = final_answer.clone();
    }
    agent_event(&app, &run, json!({"ts": now_s(), "type": "final", "text": final_answer}));
    audit(&app, &id, "(session)", &json!({"engine": "native",
        "use_kali_mcp": modes.kali, "use_devops_mcp": modes.devops,
        "use_mikrotik_mcp": modes.mikrotik}), status, &truncate(&final_answer, 300));
    // Deterministic daily-log summary (server-side, every session).
    let steps_done = run.inner.lock().unwrap().steps;
    append_daily_log(&app, &id, &task, &model, status, steps_done,
                     &tools_used, &final_answer);
}
