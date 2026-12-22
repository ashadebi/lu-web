# LU Web

A self-hosted, local-first AI studio and autonomous agent web UI, written in
Rust (Axum) as a single binary with an embedded frontend. It fronts local
model backends (Ollama, llama.cpp servers, ComfyUI) and adds a tool-using
agent with persistent memory, skills, and MCP integrations.

> **Security first:** LU Web can execute shell commands and control Docker,
> systemd services, and network devices through its agent tools. Run it on a
> trusted LAN only, always behind its token auth. Never expose it directly to
> the public internet.

## Features

- **Chat** — streaming chat against local Ollama models and optional
  llama.cpp backends (Qwen4/Betelgeuse, Muse Glimmer, Qwensploit), with image
  attachments on vision-capable models, context-size selection, model
  load/unload, and automatic VRAM hand-over between backends.
- **Create** — image generation/editing, character, animation (text/image to
  video), music, and lipsync lanes driven by ComfyUI workflows.
- **Voice** — browser Web Speech in/out with a selectable chat model.
- **Agent (LU Native)** — an autonomous tool-using loop in Rust: shell exec in
  a workspace, file read/write, HTTP fetch, web search, image generation,
  system info, persistent memory, procedural skills, and a "brain"
  (SOUL/AGENTS/USER/TOOLS/MEMORY/IDENTITY files) loaded into every run.
  Per-model context budgets with automatic compaction keep long runs alive.
- **Agent (Hermes)** — optional second engine: NousResearch Hermes Agent
  running isolated in a container, sharing the same workspace, memory, and
  skills, with its own session search, skill management, and cron.
- **MCP integrations** (per-server toggles in the agent header; all off =
  direct agent without MCP):
  - **Kali** — Kali Linux container with an MCP server (nmap, gobuster, dirb,
    nikto, sqlmap, Metasploit, hydra, john, WPScan, enum4linux).
  - **DevOps** — Rust MCP server: Docker list/inspect/logs/stats, systemd
    status/journal, listening ports, disk, HTTP/DNS checks, SSL certificate
    checks (expiry/SAN/issuer/chain), local certificate scan, nginx status
    and config test; write actions (container/service restart, webserver
    reload) always need approval. No arbitrary shell, no delete/prune.
  - **MikroTik** — Rust MCP server over the RouterOS REST API: resources,
    interfaces, IPs, routes, BGP, firewall, DHCP leases, neighbors, logs,
    ping from router, queues; write actions (enable/disable interface or
    rule, address-list add/remove) always need approval. Devices are added in
    the UI panel; passwords are stored AES-256-GCM-encrypted and never shown.
    You must add your own router — none is preconfigured.
- **Approvals** — intrusive/write actions stop at a large approval bar pinned
  to the bottom of the agent view, showing the exact tool and arguments.
  Note: for the Hermes engine, approvals are currently manual even when
  AUTO-APPROVE is on.
- **Max steps** — configurable 1–2000, default 200, with a live step counter
  and a repetition-loop warning.
- **Anti-repetition profiles** — every Hermes-capable model runs a 64K-context
  variant with tuned sampling (temperature, repeat/presence penalty, output
  cap); a repetition stop triggers one automatic retry with stricter
  instructions instead of dumping raw JSON.

## Prerequisites

- Linux host (developed on Debian 13), Rust toolchain (`cargo`) to build.
- [Ollama](https://ollama.com) for chat/agent models.
- Optional: [ComfyUI](https://github.com/comfyanonymous/ComfyUI) for the
  Create lanes; llama.cpp `llama-server` builds for the extra GGUF backends;
  Docker for the Kali and Hermes containers.
- A GPU is strongly recommended for local models; everything else is CPU.

## Install

```bash
git clone https://github.com/ashadebi/lu-web.git
cd lu-web
cargo build --release
sudo install -m755 target/release/lu-web /opt/lu-web/lu-web
sudo mkdir -p /opt/lu-web/agent-workspace /opt/lu-web/agent-sessions
```

Generate a token and run it (bind to your LAN address, not 0.0.0.0, unless
you fully understand the risk):

```bash
export LU_TOKEN="$(openssl rand -hex 24)"   # save this; you log in with it
export LU_BIND="192.168.1.10:8190"          # your LAN IP
export OLLAMA_URL="http://127.0.0.1:11434"
export COMFY_URL="http://127.0.0.1:8188"    # optional
/opt/lu-web/lu-web
```

### systemd unit (example)

```ini
[Unit]
Description=LU Web
After=network-online.target

[Service]
Environment=LU_BIND=192.168.1.10:8190
Environment=OLLAMA_URL=http://127.0.0.1:11434
Environment=COMFY_URL=http://127.0.0.1:8188
ExecStart=/bin/sh -c 'LU_TOKEN=$(cat /path/to/lu-web-token.txt) exec /opt/lu-web/lu-web'
Restart=on-failure

[Install]
WantedBy=multi-user.target
```

Store the token in a root-only file (`chmod 600 /path/to/lu-web-token.txt`).

### Environment variables

| Variable | Default | Purpose |
|---|---|---|
| `LU_TOKEN` | *(required, ≥16 chars)* | Login/API token (`X-LU-Token` header) |
| `LU_BIND` | `127.0.0.1:8190` | Listen address — set to your LAN IP |
| `OLLAMA_URL` | `http://127.0.0.1:11435` | Ollama endpoint |
| `COMFY_URL` | `http://127.0.0.1:8188` | ComfyUI endpoint |
| `BETELGEUSE_URL` / `GLIMMER_URL` / `QWENSPLOIT_URL` | `127.0.0.1:8191/8192/8193` | Optional llama.cpp backends |
| `COMFY_OUTPUT` / `COMFY_INPUT` / `COMFY_MODELS` | `/opt/comfyui/...` | ComfyUI directories |
| `AGENT_WORKSPACE` | `/opt/lu-web/agent-workspace` | Agent working directory |
| `AGENT_SESSIONS` | `/opt/lu-web/agent-sessions` | Saved agent sessions |
| `AGENT_AUDIT` | `/opt/lu-web/agent-audit.log` | Agent audit log |

### Optional components

- **DevOps + MikroTik MCP servers** (`mcp-servers/`, Rust): build with
  `cargo build --release` in that folder; example units are in
  `mcp-servers/systemd/`. They listen on `127.0.0.1:8643` (DevOps) and
  `127.0.0.1:8644` (MikroTik) behind a root-only bearer token.
- **Kali MCP** (`kali/`): `docker compose up -d --build` — API on
  `127.0.0.1:5000` only; the upstream Kali API has no auth, never bind it to
  LAN/public.
- **Hermes engine** (`hermes/`): compose file, config, seed memory/skills,
  MCP proxies, and per-model llama.cpp run scripts/services for the
  64K-context Hermes variants (ports 8194–8196). Hermes API stays on
  `127.0.0.1:8642`; gateway messaging is not enabled.

## Usage

1. Open `http://<your-lan-ip>:8190/` and enter your `LU_TOKEN`.
2. **Chat / Create / Voice** — pick a model; LU Web loads it and frees VRAM
   from other backends automatically.
3. **Agent** — choose engine (**LU Native** or **Hermes**), model, max steps
   (default 200), AUTO-APPROVE, and which MCP servers are enabled
   (Kali / DevOps / MikroTik; all off = direct mode). Type a task and Run;
   watch the live trace in the centre, manage brain/skills/devices in the
   right panel, and approve or reject intrusive actions in the bottom bar.
4. **MikroTik** — add your router in the MikroTik panel (host, port,
   username, password, HTTP/HTTPS, TLS verify toggle), test the connection,
   then ask the agent about it.
5. **Models / Status** — see loaded backends and free VRAM.

Agent scope rules baked into the seed brain/skills: only test systems you own
or that are explicitly in scope, read-only first, and write/brute-force/
exploitation steps need explicit per-target permission. Edit
`agent-brain-seed/` and `agent-skills-seed/` to make them yours.

## Architecture

```
Browser (LAN, token) ──► lu-web :8190 ──► Ollama / llama.cpp backends (localhost)
                              │           ComfyUI (localhost)
                              ├─► Hermes container API 127.0.0.1:8642
                              ├─► Kali MCP container 127.0.0.1:5000
                              ├─► DevOps MCP 127.0.0.1:8643
                              └─► MikroTik MCP 127.0.0.1:8644 ──► your RouterOS devices
```

Only LU Web itself is LAN-facing; every backend and MCP server binds
localhost. Agent sessions, audit log, brain, and skills live under
`/opt/lu-web/` by default.

## Repository layout

- `src/main.rs`, `static/index.html` — the LU Web server and embedded UI
- `mcp-servers/` — Rust DevOps + MikroTik MCP servers and systemd units
- `kali/` — Kali Linux MCP container (Dockerfile + compose)
- `hermes/` — Hermes engine config, seed, proxies, model run scripts
- `agent-brain-seed/`, `agent-skills-seed/` — starter brain and skills

## License

No license file yet — all rights reserved by the author until one is added.
Third-party components (Hermes Agent, Kali tools, models) keep their own
licenses; model weights are not included in this repository.
