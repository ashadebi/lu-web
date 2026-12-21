// LU MCP servers: DevOps + MikroTik, real MCP JSON-RPC over HTTP,
// localhost only, bearer token from /opt/lu-mcp/token.txt.
// No arbitrary shell: every tool is a fixed argv / fixed REST path.
// Read tools are auto; write tools are classified in tools/list
// annotations and gated by approval in LU Web (native) / Hermes trust.
use aes_gcm::{aead::{Aead, KeyInit}, Aes256Gcm, Key, Nonce};
use axum::{extract::{Path, State}, http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response}, routing::{get, post}, Json, Router};
use base64::{engine::general_purpose::STANDARD, Engine};
use rand::RngCore;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{collections::HashMap, io::Write as _, path::{Path as FsPath, PathBuf},
    sync::{Arc, Mutex}, time::{Duration, SystemTime, UNIX_EPOCH}};

const DATA_DIR: &str = "/opt/lu-mcp";
fn now_s() -> u64 { SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs() }
fn trunc(s: &str, max: usize) -> String {
    if s.chars().count() <= max { s.to_string() }
    else { format!("{}\n…[truncated, {} chars total]", s.chars().take(max).collect::<String>(), s.chars().count()) }
}
fn token() -> String {
    std::fs::read_to_string(format!("{DATA_DIR}/token.txt")).unwrap_or_default().trim().to_string()
}
fn audit(server: &str, tool: &str, args: &Value, ok: bool, note: &str) {
    let mut a = args.clone();
    if let Some(o) = a.as_object_mut() {
        for k in ["password", "token", "secret"] { o.remove(k); }
    }
    let line = json!({"ts": now_s(), "server": server, "tool": tool,
        "args": trunc(&a.to_string(), 500), "ok": ok, "note": trunc(note, 200)}).to_string();
    let _ = std::fs::create_dir_all(DATA_DIR);
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true)
        .open(format!("{DATA_DIR}/audit.log")) {
        let _ = writeln!(f, "{line}");
    }
}
fn auth_ok(h: &HeaderMap) -> bool {
    let t = token();
    !t.is_empty() && h.get("authorization").and_then(|v| v.to_str().ok())
        .map(|v| v == format!("Bearer {t}")).unwrap_or(false)
}
fn run_cmd(prog: &str, args: &[&str], timeout_s: u64) -> Result<String, String> {
    // Fixed argv only; callers validate every interpolated value.
    let mut cmd = std::process::Command::new(prog);
    cmd.args(args).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped());
    let mut child = cmd.spawn().map_err(|e| format!("{prog}: {e}"))?;
    let deadline = std::time::Instant::now() + Duration::from_secs(timeout_s);
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) => {
                if std::time::Instant::now() > deadline {
                    let _ = child.kill();
                    return Err(format!("{prog} timed out after {timeout_s}s"));
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            Err(e) => return Err(format!("{prog}: {e}")),
        }
    }
    let out = child.wait_with_output().map_err(|e| e.to_string())?;
    let mut s = String::from_utf8_lossy(&out.stdout).to_string();
    let err = String::from_utf8_lossy(&out.stderr).to_string();
    if !err.trim().is_empty() { s.push_str(&format!("\n[stderr]\n{err}")); }
    s.push_str(&format!("\n[exit {}]", out.status.code().unwrap_or(-1)));
    Ok(s)
}
fn valid_name(s: &str) -> bool {
    !s.is_empty() && s.len() <= 128
        && s.chars().all(|c| c.is_ascii_alphanumeric() || "._@-".contains(c))
        && !s.starts_with('-')
}
fn valid_host(s: &str) -> bool {
    !s.is_empty() && s.len() <= 253
        && s.chars().all(|c| c.is_ascii_alphanumeric() || ".-_".contains(c))
        && !s.starts_with('-') && !s.contains("..")
}
fn arg_str(a: &Value, k: &str) -> Result<String, String> {
    a[k].as_str().map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty()).ok_or_else(|| format!("argumen '{k}' wajib string non-kosong"))
}
fn arg_tail(a: &Value) -> usize {
    a["tail"].as_u64().unwrap_or(100).clamp(1, 500) as usize
}
fn redact_secrets(s: &str) -> String {
    // Redact KEY=value / "KEY": "value" for secret-looking keys.
    let mut out = String::new();
    for line in s.lines() {
        let low = line.to_lowercase();
        if ["password", "passwd", "secret", "token", "api_key", "apikey",
            "private_key", "authorization", "credential"]
            .iter().any(|k| low.contains(k)) && (line.contains('=') || line.contains(':')) {
            let cut = line.find(['=', ':']).unwrap();
            out.push_str(&line[..=cut]);
            out.push_str(" [REDACTED]\n");
        } else { out.push_str(line); out.push('\n'); }
    }
    out
}

#[derive(Clone)]
struct Srv { kind: String } // devops | mikrotik

fn tool_def(name: &str, desc: &str, props: Value, req: &[&str], write: bool) -> Value {
    json!({"name": name, "description": desc,
        "inputSchema": {"type": "object", "properties": props, "required": req},
        "annotations": {"readOnlyHint": !write, "destructiveHint": write}})
}
fn s() -> Value { json!({"type": "string"}) }
fn n() -> Value { json!({"type": "number"}) }
fn b() -> Value { json!({"type": "boolean"}) }

fn devops_tools() -> Vec<Value> {
    vec![
        tool_def("docker_list", "List docker containers (name,image,status,ports)", json!({"all": b()}), &[], false),
        tool_def("docker_inspect", "Inspect one container; Env secrets redacted", json!({"container": s()}), &["container"], false),
        tool_def("docker_logs", "Tail container logs (max 500 lines)", json!({"container": s(), "tail": n()}), &["container"], false),
        tool_def("docker_stats", "CPU/mem/net stats snapshot of running containers", json!({}), &[], false),
        tool_def("docker_images", "List docker images", json!({}), &[], false),
        tool_def("docker_networks", "List docker networks", json!({}), &[], false),
        tool_def("docker_volumes", "List docker volumes", json!({}), &[], false),
        tool_def("service_status", "systemctl status of one service", json!({"service": s()}), &["service"], false),
        tool_def("service_journal", "journalctl tail of one service (max 500)", json!({"service": s(), "tail": n()}), &["service"], false),
        tool_def("listening_ports", "Listening TCP/UDP sockets (ss)", json!({}), &[], false),
        tool_def("disk_usage", "df -h + docker system df", json!({}), &[], false),
        tool_def("http_check", "HTTP GET check: status, timing, headers", json!({"url": s()}), &["url"], false),
        tool_def("dns_check", "Resolve hostname A/AAAA/CNAME/MX/TXT", json!({"host": s()}), &["host"], false),
        tool_def("ssl_check", "TLS cert check host:port/SNI: expiry days, SAN, issuer, chain", json!({"host": s(), "port": n(), "server_name": s()}), &["host"], false),
        tool_def("ssl_local_certs", "Scan local public certs (letsencrypt/ssl dirs): expiry per cert. Never reads private keys", json!({}), &[], false),
        tool_def("webserver_status", "nginx version+config test+vhosts; apache/caddy presence", json!({}), &[], false),
        tool_def("webserver_error_log", "Tail nginx error log (max 500)", json!({"tail": n()}), &[], false),
        tool_def("docker_restart", "WRITE approval: restart one named container", json!({"container": s()}), &["container"], true),
        tool_def("docker_start", "WRITE approval: start one named container", json!({"container": s()}), &["container"], true),
        tool_def("docker_stop", "WRITE approval: stop one named container", json!({"container": s()}), &["container"], true),
        tool_def("service_restart", "WRITE approval: restart one systemd service (critical services refused)", json!({"service": s()}), &["service"], true),
        tool_def("service_reload", "WRITE approval: reload one systemd service (critical services refused)", json!({"service": s()}), &["service"], true),
        tool_def("webserver_reload", "WRITE approval: nginx -t then reload nginx only if config valid", json!({}), &[], true),
    ]
}
const DEVOPS_WRITE: &[&str] = &["docker_restart", "docker_start", "docker_stop",
    "service_restart", "service_reload", "webserver_reload"];

fn mikrotik_tools() -> Vec<Value> {
    let d = json!({"device": s()});
    vec![
        tool_def("device_list", "List configured MikroTik devices (no credentials)", json!({}), &[], false),
        tool_def("system_resource", "RouterOS /system/resource", d.clone(), &["device"], false),
        tool_def("interfaces", "List interfaces with running/disabled state", d.clone(), &["device"], false),
        tool_def("ip_addresses", "List IP addresses", d.clone(), &["device"], false),
        tool_def("routes", "List IP routes (capped)", d.clone(), &["device"], false),
        tool_def("bgp_sessions", "BGP sessions/connections", d.clone(), &["device"], false),
        tool_def("firewall_filter", "Firewall filter rules", d.clone(), &["device"], false),
        tool_def("firewall_nat", "Firewall NAT rules", d.clone(), &["device"], false),
        tool_def("dhcp_leases", "DHCP leases", d.clone(), &["device"], false),
        tool_def("neighbors", "IP neighbors (discovery)", d.clone(), &["device"], false),
        tool_def("router_logs", "Router log tail", json!({"device": s(), "tail": n()}), &["device"], false),
        tool_def("ping_from_router", "Ping from router (count max 10)", json!({"device": s(), "address": s(), "count": n()}), &["device", "address"], false),
        tool_def("wireless_registrations", "Wireless registration table", d.clone(), &["device"], false),
        tool_def("queues", "Simple queues + queue tree", d.clone(), &["device"], false),
        tool_def("interface_set_disabled", "WRITE approval: enable/disable interface by name", json!({"device": s(), "interface": s(), "disabled": b()}), &["device", "interface", "disabled"], true),
        tool_def("firewall_rule_set_disabled", "WRITE approval: enable/disable firewall rule by .id (filter|nat)", json!({"device": s(), "table": s(), "id": s(), "disabled": b()}), &["device", "table", "id", "disabled"], true),
        tool_def("address_list_add", "WRITE approval: add firewall address-list entry", json!({"device": s(), "list": s(), "address": s(), "comment": s()}), &["device", "list", "address"], true),
        tool_def("address_list_remove", "WRITE approval: remove address-list entry by list+address", json!({"device": s(), "list": s(), "address": s()}), &["device", "list", "address"], true),
    ]
}
const MIKROTIK_WRITE: &[&str] = &["interface_set_disabled",
    "firewall_rule_set_disabled", "address_list_add", "address_list_remove"];

// ---------------- DevOps tools ----------------
async fn devops_call(name: &str, a: &Value) -> Result<String, String> {
    let tail = arg_tail(a).to_string();
    match name {
        "docker_list" => {
            let mut args = vec!["ps", "--format",
                "{{.Names}}\t{{.Image}}\t{{.Status}}\t{{.Ports}}"];
            if a["all"].as_bool().unwrap_or(true) { args.insert(1, "-a"); }
            run_cmd("docker", &args, 30)
        }
        "docker_inspect" => {
            let c = arg_str(a, "container")?;
            if !valid_name(&c) { return Err("nama container tidak valid".into()); }
            let raw = run_cmd("docker", &["inspect", &c], 30)?;
            let body = raw.split("\n[exit").next().unwrap_or("[]");
            let json_part = match body.rfind(']') {
                Some(i) => &body[..=i], None => "[]",
            };
            let v: Value = serde_json::from_str(json_part).unwrap_or(json!([]));
            let o = &v[0];
            let env: Vec<String> = o.pointer("/Config/Env").and_then(|e| e.as_array())
                .map(|arr| arr.iter().filter_map(|e| e.as_str()).map(|e| {
                    let k = e.split('=').next().unwrap_or("");
                    format!("{k}=[REDACTED]")
                }).collect()).unwrap_or_default();
            Ok(json!({"name": o["Name"], "image": o.pointer("/Config/Image"),
                "state": o["State"], "restart_policy": o.pointer("/HostConfig/RestartPolicy"),
                "ports": o.pointer("/NetworkSettings/Ports"),
                "mounts": o["Mounts"], "env_keys_redacted": env,
                "cmd": o.pointer("/Config/Cmd")}).to_string())
        }
        "docker_logs" => {
            let c = arg_str(a, "container")?;
            if !valid_name(&c) { return Err("nama container tidak valid".into()); }
            Ok(redact_secrets(&run_cmd("docker", &["logs", "--tail", &tail, &c], 30)?))
        }
        "docker_stats" => run_cmd("docker", &["stats", "--no-stream", "--format",
            "{{.Name}}\t{{.CPUPerc}}\t{{.MemUsage}}\t{{.NetIO}}\t{{.BlockIO}}"], 30),
        "docker_images" => run_cmd("docker", &["images", "--format",
            "{{.Repository}}:{{.Tag}}\t{{.ID}}\t{{.Size}}\t{{.CreatedSince}}"], 30),
        "docker_networks" => run_cmd("docker", &["network", "ls"], 30),
        "docker_volumes" => run_cmd("docker", &["volume", "ls"], 30),
        "service_status" => {
            let svc = arg_str(a, "service")?;
            if !valid_name(&svc) { return Err("nama service tidak valid".into()); }
            run_cmd("systemctl", &["status", &svc, "--no-pager", "-l", "-n", "20"], 30)
        }
        "service_journal" => {
            let svc = arg_str(a, "service")?;
            if !valid_name(&svc) { return Err("nama service tidak valid".into()); }
            Ok(redact_secrets(&run_cmd("journalctl",
                &["-u", &svc, "-n", &tail, "--no-pager", "-o", "short-iso"], 30)?))
        }
        "listening_ports" => run_cmd("ss", &["-ltnup"], 30),
        "disk_usage" => Ok(format!("{}\n{}",
            run_cmd("df", &["-h", "-x", "tmpfs", "-x", "devtmpfs"], 30)?,
            run_cmd("docker", &["system", "df"], 60).unwrap_or_default())),
        "http_check" => {
            let url = arg_str(a, "url")?;
            if !(url.starts_with("http://") || url.starts_with("https://")) || url.len() > 2048 {
                return Err("url harus http(s):// dan <=2048 char".into());
            }
            let client = reqwest::Client::builder().timeout(Duration::from_secs(20))
                .redirect(reqwest::redirect::Policy::limited(5)).build().unwrap();
            let t0 = std::time::Instant::now();
            let r = client.get(&url).send().await.map_err(|e| format!("http_check: {e}"))?;
            let status = r.status();
            let headers: Vec<String> = r.headers().iter()
                .filter(|(k, _)| !["set-cookie", "authorization"].contains(&k.as_str()))
                .map(|(k, v)| format!("{k}: {}", v.to_str().unwrap_or("?"))).collect();
            let body = r.text().await.unwrap_or_default();
            Ok(format!("{url}\nstatus: {status}\ntime_ms: {}\n{}\nbody_bytes: {}\nbody_head:\n{}",
                t0.elapsed().as_millis(), headers.join("\n"), body.len(), trunc(&body, 1000)))
        }
        "dns_check" => {
            let host = arg_str(a, "host")?;
            if !valid_host(&host) { return Err("host tidak valid".into()); }
            let mut out = String::new();
            for t in ["A", "AAAA", "CNAME", "MX", "TXT"] {
                let r = run_cmd("dig", &["+short", &host, t], 15)
                    .unwrap_or_else(|e| e);
                out.push_str(&format!("{t}: {}\n", r.lines()
                    .filter(|l| !l.starts_with("[exit")).collect::<Vec<_>>().join(", ")));
            }
            Ok(out)
        }
        "ssl_check" => {
            let host = arg_str(a, "host")?;
            if !valid_host(&host) { return Err("host tidak valid".into()); }
            let port = a["port"].as_u64().unwrap_or(443);
            if port == 0 || port > 65535 { return Err("port tidak valid".into()); }
            let sni = a["server_name"].as_str().unwrap_or(&host).to_string();
            if !valid_host(&sni) { return Err("server_name tidak valid".into()); }
            ssl_check(&host, port, &sni)
        }
        "ssl_local_certs" => ssl_local_certs(),
        "webserver_status" => webserver_status(),
        "webserver_error_log" => {
            let p = "/var/log/nginx/error.log";
            if !FsPath::new(p).exists() { return Ok("nginx error log tidak ada".into()); }
            Ok(redact_secrets(&run_cmd("tail", &["-n", &tail, p], 15)?))
        }
        "docker_restart" | "docker_start" | "docker_stop" => {
            let c = arg_str(a, "container")?;
            if !valid_name(&c) { return Err("nama container tidak valid".into()); }
            let verb = name.trim_start_matches("docker_");
            run_cmd("docker", &[verb, &c], 120)
        }
        "service_restart" | "service_reload" => {
            let svc = arg_str(a, "service")?;
            if !valid_name(&svc) { return Err("nama service tidak valid".into()); }
            let base = svc.trim_end_matches(".service").to_lowercase();
            const CRITICAL: &[&str] = &["docker", "ssh", "sshd", "lu-web", "networking",
                "systemd-networkd", "systemd-resolved", "dbus", "cron", "lu-mcp-devops",
                "lu-mcp-mikrotik", "containerd"];
            if CRITICAL.contains(&base.as_str()) {
                return Err(format!("service kritis '{svc}' ditolak MCP DevOps"));
            }
            let verb = if name == "service_restart" { "restart" } else { "reload" };
            run_cmd("systemctl", &[verb, &svc], 120)?;
            run_cmd("systemctl", &["is-active", &svc], 15)
        }
        "webserver_reload" => {
            let test = run_cmd("nginx", &["-t"], 30)?;
            if !test.contains("test is successful") {
                return Err(format!("nginx -t gagal, reload dibatalkan:\n{test}"));
            }
            run_cmd("systemctl", &["reload", "nginx"], 60)?;
            Ok(format!("{test}\nnginx reloaded"))
        }
        _ => Err(format!("tool devops '{name}' tidak dikenal")),
    }
}

fn ssl_check(host: &str, port: u64, sni: &str) -> Result<String, String> {
    // openssl s_client with fixed argv; host/sni validated above.
    let connect = format!("{host}:{port}");
    let script = format!(
        "echo | openssl s_client -connect {connect} -servername {sni} -showcerts 2>/dev/null");
    let raw = run_cmd("bash", &["-c", &script], 30)?;
    let mut certs: Vec<String> = Vec::new();
    let mut cur = String::new();
    for line in raw.lines() {
        if line.contains("BEGIN CERTIFICATE") { cur = String::new(); }
        if !cur.is_empty() || line.contains("BEGIN CERTIFICATE") {
            cur.push_str(line); cur.push('\n');
        }
        if line.contains("END CERTIFICATE") { certs.push(cur.clone()); cur.clear(); }
    }
    if certs.is_empty() {
        return Err(format!("tidak ada sertifikat dari {connect} (SNI {sni}): {}",
            trunc(&raw, 500)));
    }
    let mut out = format!("{connect} SNI={sni} chain_certs={}\n", certs.len());
    for (i, pem) in certs.iter().enumerate() {
        out.push_str(&format!("--- cert[{i}] {} ---\n",
            if i == 0 { "leaf" } else { "chain" }));
        out.push_str(&parse_cert_pem(pem));
    }
    let verify = raw.lines().find(|l| l.contains("Verify return code"))
        .unwrap_or("Verify return code: ?");
    out.push_str(&format!("{verify}\n"));
    Ok(out)
}
fn parse_cert_pem(pem: &str) -> String {
    let tmp = format!("/tmp/lu-mcp-cert-{}.pem", std::process::id());
    if std::fs::write(&tmp, pem).is_err() { return "parse gagal\n".into(); }
    let r = run_cmd("openssl", &["x509", "-in", &tmp, "-noout", "-subject",
        "-issuer", "-dates", "-ext", "subjectAltName"], 15)
        .unwrap_or_else(|e| e);
    let _ = std::fs::remove_file(&tmp);
    // expiry days from notAfter
    let mut days = String::new();
    if let Some(line) = r.lines().find(|l| l.starts_with("notAfter=")) {
        let date = line.trim_start_matches("notAfter=");
        if let Ok(epoch) = run_cmd("date", &["-d", date, "+%s"], 10) {
            if let Ok(e) = epoch.lines().next().unwrap_or("0").parse::<i64>() {
                days = format!("expiry_days: {}\n", (e - now_s() as i64) / 86400);
            }
        }
    }
    format!("{days}{}", r.lines().filter(|l| !l.starts_with("[exit"))
        .collect::<Vec<_>>().join("\n")) + "\n"
}
fn ssl_local_certs() -> Result<String, String> {
    let mut paths: Vec<PathBuf> = Vec::new();
    for dir in ["/etc/letsencrypt/live", "/etc/ssl/certs", "/etc/nginx/ssl",
                "/opt/lu-web/certs"] {
        if let Ok(rd) = std::fs::read_dir(dir) {
            for e in rd.flatten() {
                let p = e.path();
                if p.is_dir() {
                    for f in ["cert.pem", "fullchain.pem"] {
                        let c = p.join(f);
                        if c.exists() { paths.push(c); break; }
                    }
                } else if p.extension().map(|x| x == "pem" || x == "crt").unwrap_or(false)
                    && !p.file_name().unwrap_or_default().to_string_lossy()
                        .to_lowercase().contains("key") {
                    paths.push(p);
                }
            }
        }
    }
    // letsencrypt/host certs first, system CA bundle last.
    paths.sort_by_key(|p| if p.to_string_lossy().contains("letsencrypt") { 0 }
        else if p.to_string_lossy().starts_with("/etc/ssl/certs") { 2 } else { 1 });
    paths.dedup();
    if paths.is_empty() { return Ok("tidak ada sertifikat lokal ditemukan".into()); }
    let mut out = format!("{} sertifikat publik lokal:\n", paths.len().min(60));
    for p in paths.iter().take(60) {
        out.push_str(&format!("== {} ==\n", p.display()));
        let r = run_cmd("openssl", &["x509", "-in", &p.to_string_lossy(),
            "-noout", "-subject", "-issuer", "-enddate"], 10)
            .unwrap_or_else(|e| e);
        out.push_str(&r.lines().filter(|l| !l.starts_with("[exit"))
            .collect::<Vec<_>>().join("\n"));
        out.push('\n');
    }
    Ok(out)
}
fn webserver_status() -> Result<String, String> {
    let mut out = String::new();
    out.push_str(&format!("nginx: {}\n", run_cmd("nginx", &["-v"], 10)
        .unwrap_or_else(|_| "tidak terinstall".into()).trim()));
    out.push_str(&format!("nginx -t: {}\n", run_cmd("nginx", &["-t"], 15)
        .unwrap_or_else(|e| e).trim()));
    out.push_str(&format!("nginx service: {}\n",
        run_cmd("systemctl", &["is-active", "nginx"], 10).unwrap_or_default().trim()));
    let mut vhosts: Vec<String> = Vec::new();
    for dir in ["/etc/nginx/sites-enabled", "/etc/nginx/conf.d"] {
        if let Ok(rd) = std::fs::read_dir(dir) {
            for e in rd.flatten() {
                if let Ok(txt) = std::fs::read_to_string(e.path()) {
                    for line in txt.lines() {
                        let l = line.trim();
                        if l.starts_with("server_name") || l.starts_with("listen") {
                            vhosts.push(format!("{}: {}", e.file_name().to_string_lossy(),
                                l.trim_end_matches(';')));
                        }
                    }
                }
            }
        }
    }
    out.push_str(&format!("vhosts ({} baris):\n{}\n", vhosts.len(),
        trunc(&vhosts.join("\n"), 4000)));
    for (name, bin) in [("apache2", "apache2"), ("caddy", "caddy")] {
        let present = run_cmd("which", &[bin], 10)
            .map(|s| s.contains('/')).unwrap_or(false);
        out.push_str(&format!("{name}: {}\n", if present { "terinstall" } else { "tidak ada" }));
    }
    Ok(out)
}

// ---------------- MikroTik devices (encrypted at rest) ----------------
#[derive(Clone, Serialize, Deserialize)]
struct Device {
    name: String, host: String, port: u16, username: String,
    password_enc: String, // base64(nonce || aes256gcm(password)), key root-only
    scheme: String,       // http | https
    verify_tls: bool,
}
fn devices_path() -> PathBuf { PathBuf::from(format!("{DATA_DIR}/mikrotik-devices.json")) }
fn key_bytes() -> Result<[u8; 32], String> {
    let p = format!("{DATA_DIR}/mikrotik.key");
    if let Ok(b) = std::fs::read(&p) {
        if b.len() == 32 { let mut k = [0u8; 32]; k.copy_from_slice(&b); return Ok(k); }
    }
    let _ = std::fs::create_dir_all(DATA_DIR);
    let mut k = [0u8; 32];
    rand::thread_rng().fill_bytes(&mut k);
    std::fs::write(&p, k).map_err(|e| e.to_string())?;
    #[cfg(unix)]
    { use std::os::unix::fs::PermissionsExt;
      let _ = std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o600)); }
    Ok(k)
}
fn enc_password(pw: &str) -> Result<String, String> {
    let cipher = Aes256Gcm::new(Key::<Aes256Gcm>::from_slice(&key_bytes()?));
    let mut nonce = [0u8; 12];
    rand::thread_rng().fill_bytes(&mut nonce);
    let ct = cipher.encrypt(Nonce::from_slice(&nonce), pw.as_bytes())
        .map_err(|e| e.to_string())?;
    let mut buf = nonce.to_vec(); buf.extend(ct);
    Ok(STANDARD.encode(buf))
}
fn dec_password(enc: &str) -> Result<String, String> {
    let buf = STANDARD.decode(enc).map_err(|e| e.to_string())?;
    if buf.len() < 13 { return Err("password_enc rusak".into()); }
    let cipher = Aes256Gcm::new(Key::<Aes256Gcm>::from_slice(&key_bytes()?));
    let pt = cipher.decrypt(Nonce::from_slice(&buf[..12]), &buf[12..])
        .map_err(|_| "dekripsi password gagal (kunci berubah?)".to_string())?;
    String::from_utf8(pt).map_err(|e| e.to_string())
}
fn load_devices() -> Vec<Device> {
    std::fs::read_to_string(devices_path())
        .ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
}
fn save_devices(devs: &[Device]) -> Result<(), String> {
    let _ = std::fs::create_dir_all(DATA_DIR);
    let tmp = format!("{DATA_DIR}/mikrotik-devices.json.tmp");
    std::fs::write(&tmp, serde_json::to_string_pretty(devs).unwrap())
        .map_err(|e| e.to_string())?;
    #[cfg(unix)]
    { use std::os::unix::fs::PermissionsExt;
      let _ = std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600)); }
    std::fs::rename(&tmp, devices_path()).map_err(|e| e.to_string())
}
fn device_public(d: &Device) -> Value {
    json!({"name": d.name, "host": d.host, "port": d.port,
        "username": d.username, "scheme": d.scheme, "verify_tls": d.verify_tls,
        "password_set": !d.password_enc.is_empty()})
}
fn get_device(name: &str) -> Result<Device, String> {
    load_devices().into_iter().find(|d| d.name == name)
        .ok_or_else(|| format!("device MikroTik '{name}' tidak terkonfigurasi; tambah lewat panel MikroTik di LU Web"))
}
async fn ros(d: &Device, method: &str, path: &str, body: Option<Value>)
    -> Result<Value, String> {
    let pw = dec_password(&d.password_enc)?;
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(25))
        .danger_accept_invalid_certs(!d.verify_tls)
        .build().map_err(|e| e.to_string())?;
    let url = format!("{}://{}:{}/rest{}", d.scheme, d.host, d.port, path);
    let mut req = match method {
        "GET" => client.get(&url), "POST" => client.post(&url),
        "PATCH" => client.patch(&url), "PUT" => client.put(&url),
        "DELETE" => client.delete(&url),
        _ => return Err("method tidak didukung".into()),
    }.basic_auth(&d.username, Some(&pw));
    if let Some(b) = body { req = req.json(&b); }
    let r = req.send().await.map_err(|e| format!(
        "RouterOS REST {} {} gagal: {}", d.name, path,
        e.to_string().replace(&pw, "[REDACTED]")))?;
    let status = r.status();
    let text = r.text().await.unwrap_or_default();
    if !status.is_success() {
        return Err(format!("RouterOS REST {path} HTTP {status}: {}",
            trunc(&text.replace(&pw, "[REDACTED]"), 500)));
    }
    if text.trim().is_empty() { return Ok(json!({"ok": true})); }
    serde_json::from_str(&text).map_err(|_| format!(
        "RouterOS REST {path}: respons bukan JSON: {}", trunc(&text, 300)))
}
fn cap_list(v: Value, cap: usize) -> String {
    if let Some(arr) = v.as_array() {
        let total = arr.len();
        let shown: Vec<Value> = arr.iter().take(cap).cloned().collect();
        format!("total={total} shown={}\n{}", shown.len(),
            serde_json::to_string_pretty(&shown).unwrap_or_default())
    } else { serde_json::to_string_pretty(&v).unwrap_or_default() }
}
async fn mikrotik_call(name: &str, a: &Value) -> Result<String, String> {
    if name == "device_list" {
        let devs: Vec<Value> = load_devices().iter().map(device_public).collect();
        return Ok(json!({"devices": devs, "count": devs.len()}).to_string());
    }
    let dev_name = arg_str(a, "device")?;
    let d = get_device(&dev_name)?;
    let get = |p: &'static str| { let d = d.clone();
        async move { ros(&d, "GET", p, None).await } };
    match name {
        "system_resource" => Ok(cap_list(get("/system/resource").await?, 1)),
        "interfaces" => Ok(cap_list(get("/interface").await?, 100)),
        "ip_addresses" => Ok(cap_list(get("/ip/address").await?, 100)),
        "routes" => Ok(cap_list(get("/ip/route").await?, 100)),
        "bgp_sessions" => {
            match get("/routing/bgp/session").await {
                Ok(v) => Ok(cap_list(v, 50)),
                Err(_) => Ok(cap_list(get("/routing/bgp/connection").await?, 50)),
            }
        }
        "firewall_filter" => Ok(cap_list(get("/ip/firewall/filter").await?, 100)),
        "firewall_nat" => Ok(cap_list(get("/ip/firewall/nat").await?, 100)),
        "dhcp_leases" => Ok(cap_list(get("/ip/dhcp-server/lease").await?, 100)),
        "neighbors" => Ok(cap_list(get("/ip/neighbor").await?, 50)),
        "router_logs" => {
            let v = get("/log").await?;
            let tail = arg_tail(a);
            if let Some(arr) = v.as_array() {
                let start = arr.len().saturating_sub(tail);
                Ok(format!("total={} shown={}\n{}", arr.len(), arr.len() - start,
                    serde_json::to_string_pretty(&arr[start..]).unwrap_or_default()))
            } else { Ok(cap_list(v, tail)) }
        }
        "ping_from_router" => {
            let addr = arg_str(a, "address")?;
            if !valid_host(&addr) { return Err("address tidak valid".into()); }
            let count = a["count"].as_u64().unwrap_or(4).clamp(1, 10);
            let v = ros(&d, "POST", "/tool/ping",
                Some(json!({"address": addr, "count": count.to_string()}))).await?;
            Ok(cap_list(v, 20))
        }
        "wireless_registrations" => Ok(cap_list(
            get("/interface/wireless/registration-table").await?, 100)),
        "queues" => {
            let simple = get("/queue/simple").await.unwrap_or(json!([]));
            let tree = get("/queue/tree").await.unwrap_or(json!([]));
            Ok(format!("simple:\n{}\ntree:\n{}", cap_list(simple, 50), cap_list(tree, 50)))
        }
        "interface_set_disabled" => {
            let iface = arg_str(a, "interface")?;
            let disabled = a["disabled"].as_bool()
                .ok_or("argumen 'disabled' wajib boolean")?;
            let list = get("/interface").await?;
            let id = list.as_array().and_then(|arr| arr.iter()
                .find(|i| i["name"].as_str() == Some(&iface)))
                .and_then(|i| i[".id"].as_str().map(String::from))
                .ok_or_else(|| format!("interface '{iface}' tidak ditemukan"))?;
            let v = ros(&d, "PATCH", &format!("/interface/{id}"),
                Some(json!({"disabled": if disabled { "yes" } else { "no" }}))).await?;
            Ok(format!("interface {iface} disabled={disabled}: {}", cap_list(v, 1)))
        }
        "firewall_rule_set_disabled" => {
            let table = arg_str(a, "table")?;
            if !["filter", "nat"].contains(&table.as_str()) {
                return Err("table harus filter|nat".into());
            }
            let id = arg_str(a, "id")?;
            if !id.chars().all(|c| c.is_ascii_alphanumeric() || c == '*') {
                return Err("id rule tidak valid".into());
            }
            let disabled = a["disabled"].as_bool()
                .ok_or("argumen 'disabled' wajib boolean")?;
            let v = ros(&d, "PATCH", &format!("/ip/firewall/{table}/{id}"),
                Some(json!({"disabled": if disabled { "yes" } else { "no" }}))).await?;
            Ok(format!("firewall {table} {id} disabled={disabled}: {}", cap_list(v, 1)))
        }
        "address_list_add" => {
            let list = arg_str(a, "list")?;
            let addr = arg_str(a, "address")?;
            if !valid_name(&list) { return Err("nama list tidak valid".into()); }
            if !(valid_host(&addr) || addr.contains('/')) {
                return Err("address tidak valid".into());
            }
            let mut body = json!({"list": list, "address": addr});
            if let Some(c) = a["comment"].as_str() { body["comment"] = json!(trunc(c, 200)); }
            let v = ros(&d, "POST", "/ip/firewall/address-list", Some(body)).await?;
            Ok(format!("address-list {list} += {addr}: {}", cap_list(v, 1)))
        }
        "address_list_remove" => {
            let list = arg_str(a, "list")?;
            let addr = arg_str(a, "address")?;
            let all = get("/ip/firewall/address-list").await?;
            let id = all.as_array().and_then(|arr| arr.iter().find(|e|
                e["list"].as_str() == Some(&list) && e["address"].as_str() == Some(&addr)))
                .and_then(|e| e[".id"].as_str().map(String::from))
                .ok_or_else(|| format!("entry {list}/{addr} tidak ditemukan"))?;
            let v = ros(&d, "DELETE",
                &format!("/ip/firewall/address-list/{id}"), None).await?;
            Ok(format!("address-list {list} -= {addr}: {}", cap_list(v, 1)))
        }
        _ => Err(format!("tool mikrotik '{name}' tidak dikenal")),
    }
}

// ---------------- MCP HTTP + admin API ----------------
async fn health(State(s): State<Arc<Srv>>) -> Response {
    let tools = if s.kind == "devops" { devops_tools() } else { mikrotik_tools() };
    let mut v = json!({"ok": true, "server": s.kind, "tools": tools.len(),
        "write_tools": tools.iter().filter(|t| t["annotations"]["destructiveHint"] == true)
            .filter_map(|t| t["name"].as_str()).collect::<Vec<_>>()});
    if s.kind == "mikrotik" { v["devices"] = json!(load_devices().len()); }
    Json(v).into_response()
}
async fn mcp(State(s): State<Arc<Srv>>, headers: HeaderMap, Json(msg): Json<Value>)
    -> Response {
    if !auth_ok(&headers) {
        return (StatusCode::UNAUTHORIZED, Json(json!({"error": "unauthorized"}))).into_response();
    }
    let method = msg["method"].as_str().unwrap_or("");
    let id = msg["id"].clone();
    let result: Result<Value, String> = async {
        match method {
            "initialize" => Ok(json!({
                "protocolVersion": msg.pointer("/params/protocolVersion")
                    .and_then(|v| v.as_str()).unwrap_or("2024-11-05"),
                "capabilities": {"tools": {}},
                "serverInfo": {"name": format!("lu-{}-mcp", s.kind), "version": "1.0.0"}})),
            "tools/list" => Ok(json!({"tools":
                if s.kind == "devops" { devops_tools() } else { mikrotik_tools() }})),
            "tools/call" => {
                let name = msg.pointer("/params/name").and_then(|v| v.as_str())
                    .unwrap_or("").to_string();
                let args = msg.pointer("/params/arguments").cloned().unwrap_or(json!({}));
                if args.to_string().len() > 20000 {
                    return Err("arguments terlalu besar".into());
                }
                let r = if s.kind == "devops" { devops_call(&name, &args).await }
                        else { mikrotik_call(&name, &args).await };
                audit(&s.kind, &name, &args, r.is_ok(),
                    r.as_ref().err().map(|e| e.as_str()).unwrap_or(""));
                match r {
                    Ok(text) => Ok(json!({"content": [{"type": "text",
                        "text": trunc(&text, 12000)}], "isError": false})),
                    Err(e) => Ok(json!({"content": [{"type": "text",
                        "text": format!("ERROR: {}", trunc(&e, 2000))}], "isError": true})),
                }
            }
            "ping" => Ok(json!({})),
            _ => Err(format!("method not found: {method}")),
        }
    }.await;
    match result {
        Ok(r) => Json(json!({"jsonrpc": "2.0", "id": id, "result": r})).into_response(),
        Err(e) => Json(json!({"jsonrpc": "2.0", "id": id,
            "error": {"code": -32601, "message": e}})).into_response(),
    }
}
// Admin device CRUD (MikroTik only); password write-only, never returned.
async fn admin_list(headers: HeaderMap) -> Response {
    if !auth_ok(&headers) { return (StatusCode::UNAUTHORIZED, Json(json!({"error":"unauthorized"}))).into_response(); }
    Json(json!({"devices": load_devices().iter().map(device_public).collect::<Vec<_>>()}))
        .into_response()
}
async fn admin_upsert(headers: HeaderMap, Json(b): Json<Value>) -> Response {
    if !auth_ok(&headers) { return (StatusCode::UNAUTHORIZED, Json(json!({"error":"unauthorized"}))).into_response(); }
    let name = b["name"].as_str().unwrap_or("").trim().to_string();
    let host = b["host"].as_str().unwrap_or("").trim().to_string();
    let username = b["username"].as_str().unwrap_or("").trim().to_string();
    let scheme = b["scheme"].as_str().unwrap_or("https").to_string();
    let port = b["port"].as_u64().unwrap_or(if scheme == "https" { 443 } else { 80 });
    if !valid_name(&name) || !valid_host(&host) || username.is_empty()
        || username.len() > 64 || !["http", "https"].contains(&scheme.as_str())
        || port == 0 || port > 65535 {
        return (StatusCode::BAD_REQUEST, Json(json!({"error":
            "validasi gagal: name/host/username/scheme/port"}))).into_response();
    }
    let mut devs = load_devices();
    let existing = devs.iter().position(|d| d.name == name);
    let password_enc = match b["password"].as_str().filter(|p| !p.is_empty()) {
        Some(pw) => match enc_password(pw) {
            Ok(e) => e,
            Err(e) => return (StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({"error": e}))).into_response(),
        },
        None => match existing {
            Some(i) => devs[i].password_enc.clone(),
            None => return (StatusCode::BAD_REQUEST, Json(json!({"error":
                "password wajib untuk device baru"}))).into_response(),
        },
    };
    let dev = Device { name: name.clone(), host, port: port as u16, username,
        password_enc, scheme, verify_tls: b["verify_tls"].as_bool().unwrap_or(true) };
    match existing { Some(i) => devs[i] = dev.clone(), None => devs.push(dev.clone()) }
    if let Err(e) = save_devices(&devs) {
        return (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({"error": e}))).into_response();
    }
    audit("mikrotik-admin", "device_upsert", &json!({"name": name}), true, "");
    Json(json!({"ok": true, "device": device_public(&dev)})).into_response()
}
async fn admin_delete(headers: HeaderMap, Path(name): Path<String>) -> Response {
    if !auth_ok(&headers) { return (StatusCode::UNAUTHORIZED, Json(json!({"error":"unauthorized"}))).into_response(); }
    let mut devs = load_devices();
    let before = devs.len();
    devs.retain(|d| d.name != name);
    if devs.len() == before {
        return (StatusCode::NOT_FOUND, Json(json!({"error": "device tidak ditemukan"}))).into_response();
    }
    let _ = save_devices(&devs);
    audit("mikrotik-admin", "device_delete", &json!({"name": name}), true, "");
    Json(json!({"ok": true})).into_response()
}
async fn admin_test(headers: HeaderMap, Path(name): Path<String>) -> Response {
    if !auth_ok(&headers) { return (StatusCode::UNAUTHORIZED, Json(json!({"error":"unauthorized"}))).into_response(); }
    let d = match get_device(&name) {
        Ok(d) => d,
        Err(e) => return (StatusCode::NOT_FOUND, Json(json!({"error": e}))).into_response(),
    };
    match ros(&d, "GET", "/system/resource", None).await {
        Ok(v) => Json(json!({"ok": true, "device": name,
            "board": v["board-name"], "version": v["version"],
            "uptime": v["uptime"]})).into_response(),
        Err(e) => Json(json!({"ok": false, "device": name, "error": e})).into_response(),
    }
}

// ---------------- Mock RouterOS (E2E only, localhost) ----------------
#[derive(Clone)]
struct Mock { state: Arc<Mutex<HashMap<String, Value>>> }
fn mock_seed() -> HashMap<String, Value> {
    let mut m = HashMap::new();
    m.insert("interface".into(), json!([
        {".id": "*1", "name": "ether1", "type": "ether", "running": "true", "disabled": "false"},
        {".id": "*2", "name": "ether2", "type": "ether", "running": "false", "disabled": "false"}]));
    m.insert("filter".into(), json!([
        {".id": "*10", "chain": "input", "action": "accept", "disabled": "false", "comment": "mock-allow"}]));
    m.insert("nat".into(), json!([
        {".id": "*20", "chain": "srcnat", "action": "masquerade", "disabled": "false"}]));
    m.insert("address-list".into(), json!([
        {".id": "*30", "list": "allow", "address": "192.0.2.10", "comment": "mock"}]));
    m
}
async fn mock_rest(State(mk): State<Mock>, headers: HeaderMap,
                   Path(path): Path<String>,
                   body: Option<Json<Value>>) -> Response {
    // Basic auth mockuser/mockpass (test fixture only).
    let expect = format!("Basic {}", STANDARD.encode("mockuser:mockpass"));
    if headers.get("authorization").and_then(|v| v.to_str().ok()) != Some(&expect) {
        return (StatusCode::UNAUTHORIZED, Json(json!({"error": "unauthorized"}))).into_response();
    }
    let p = format!("/{path}");
    let b = body.map(|Json(v)| v).unwrap_or(json!({}));
    let mut st = mk.state.lock().unwrap();
    let simple: HashMap<&str, Value> = HashMap::from([
        ("/system/resource", json!({"board-name": "MOCK-RB", "version": "7.15 (mock)",
            "uptime": "1d2h", "cpu-load": "3", "free-memory": "100000000"})),
        ("/ip/address", json!([{".id": "*1", "address": "192.0.2.1/24", "interface": "ether1"}])),
        ("/ip/route", json!([{".id": "*1", "dst-address": "0.0.0.0/0", "gateway": "192.0.2.254", "active": "true"}])),
        ("/routing/bgp/session", json!([{".id": "*1", "name": "peer1", "remote.address": "192.0.2.2", "established": "true"}])),
        ("/ip/dhcp-server/lease", json!([{".id": "*1", "address": "192.0.2.50", "mac-address": "AA:BB:CC:DD:EE:FF", "status": "bound"}])),
        ("/ip/neighbor", json!([{".id": "*1", "address": "192.0.2.2", "identity": "mock-neighbor", "interface": "ether1"}])),
        ("/log", json!([{".id": "*1", "time": "12:00:00", "topics": "system", "message": "mock log"}])),
        ("/interface/wireless/registration-table", json!([])),
        ("/queue/simple", json!([{".id": "*1", "name": "q1", "target": "192.0.2.0/24"}])),
        ("/queue/tree", json!([])),
    ]);
    if let Some(v) = simple.get(p.as_str()) { return Json(v.clone()).into_response(); }
    match p.as_str() {
        "/interface" => Json(st["interface"].clone()).into_response(),
        "/ip/firewall/filter" => Json(st["filter"].clone()).into_response(),
        "/ip/firewall/nat" => Json(st["nat"].clone()).into_response(),
        "/ip/firewall/address-list" => {
            if b.get("list").is_some() { // POST add (method merged below)
                let id = format!("*{}", 31 + st["address-list"].as_array().unwrap().len());
                let entry = json!({".id": id, "list": b["list"], "address": b["address"],
                    "comment": b["comment"]});
                st.get_mut("address-list").unwrap().as_array_mut().unwrap().push(entry.clone());
                Json(entry).into_response()
            } else { Json(st["address-list"].clone()).into_response() }
        }
        "/tool/ping" => Json(json!([
            {"seq": "0", "host": b["address"], "time": "1ms", "status": "ok"},
            {"seq": "1", "host": b["address"], "time": "1ms", "status": "ok"}])).into_response(),
        _ => {
            // PATCH /interface/*1, /ip/firewall/filter/*10, DELETE address-list/*30
            for (prefix, key) in [("/interface/", "interface"),
                                  ("/ip/firewall/filter/", "filter"),
                                  ("/ip/firewall/nat/", "nat"),
                                  ("/ip/firewall/address-list/", "address-list")] {
                if let Some(id) = p.strip_prefix(prefix) {
                    if key == "address-list" && b.get("disabled").is_none() {
                        st.get_mut(key).unwrap().as_array_mut().unwrap()
                            .retain(|e| e[".id"].as_str() != Some(id));
                        return Json(json!({"ok": true, "removed": id})).into_response();
                    }
                    if let Some(arr) = st.get_mut(key).and_then(|v| v.as_array_mut()) {
                        for e in arr.iter_mut() {
                            if e[".id"].as_str() == Some(id) {
                                if let Some(dis) = b.get("disabled") {
                                    e["disabled"] = json!(if dis.as_str() == Some("yes")
                                        { "true" } else { "false" });
                                }
                                return Json(e.clone()).into_response();
                            }
                        }
                    }
                    return (StatusCode::NOT_FOUND,
                        Json(json!({"error": "id tidak ditemukan"}))).into_response();
                }
            }
            (StatusCode::NOT_FOUND, Json(json!({"error": format!("mock path {p}")}))).into_response()
        }
    }
}

#[tokio::main]
async fn main() {
    let kind = std::env::args().nth(1).unwrap_or_else(|| "devops".into());
    if kind == "mock-mikrotik" {
        let port: u16 = std::env::var("LU_MOCK_PORT").ok()
            .and_then(|v| v.parse().ok()).unwrap_or(8645);
        let mk = Mock { state: Arc::new(Mutex::new(mock_seed())) };
        let app = Router::new()
            .route("/rest/{*path}", get(mock_rest).post(mock_rest)
                .patch(mock_rest).delete(mock_rest))
            .with_state(mk);
        let l = tokio::net::TcpListener::bind(("127.0.0.1", port)).await.unwrap();
        println!("mock-routeros listening 127.0.0.1:{port}");
        axum::serve(l, app).await.unwrap();
        return;
    }
    let port: u16 = match kind.as_str() {
        "devops" => 8643, "mikrotik" => 8644,
        other => { eprintln!("mode tidak dikenal: {other} (devops|mikrotik|mock-mikrotik)");
                   std::process::exit(2); }
    };
    let port: u16 = std::env::var("LU_MCP_PORT").ok()
        .and_then(|v| v.parse().ok()).unwrap_or(port);
    let srv = Arc::new(Srv { kind: kind.clone() });
    let mut app = Router::new()
        .route("/health", get(health))
        .route("/mcp", post(mcp))
        .with_state(srv);
    if kind == "mikrotik" {
        app = app.merge(Router::new()
            .route("/admin/devices", get(admin_list).post(admin_upsert))
            .route("/admin/devices/{name}", axum::routing::delete(admin_delete))
            .route("/admin/devices/{name}/test", post(admin_test)));
    }
    let l = tokio::net::TcpListener::bind(("127.0.0.1", port)).await.unwrap();
    println!("lu-{kind}-mcp listening 127.0.0.1:{port}");
    axum::serve(l, app).await.unwrap();
}
