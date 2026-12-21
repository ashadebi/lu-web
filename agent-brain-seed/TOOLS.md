# TOOLS.md — catatan lingkungan your-server

## LU Web & workspace
- LU Web LAN-only http://127.0.0.1:8190, token auth (token hanya di file
  root server; jangan pernah baca/cetak). Source ~/workspace/lu-web di
  mesin asisten; binary /opt/lu-web/lu-web, service lu-web.
- Workspace agent: /opt/lu-web/agent-workspace (exec di sini, write_file
  hanya di sini). Sesi: /opt/lu-web/agent-sessions/*.json. Audit:
  /opt/lu-web/agent-audit.log. Brain + agent-skills/ + memory/ di workspace.
- Approval bar nempel di bawah halaman Agent; intrusif selalu approval.

## Backend model (VRAM saling eksklusif, auto-start/stop LU Web)
- RTX 4000 20,5 GB. Ollama 127.0.0.1:11435 (agent ctx 16384, default
  qwen3-coder:30b). ComfyUI 127.0.0.1:8188 (FLUX dll).
- Betelgeuse Qwen4-35B 127.0.0.1:8191 ctx 32768. Muse Glimmer 30B
  127.0.0.1:8192 ctx 8192 (ketat, VRAM ~20,0/20,5 GB, jangan naikkan).
  Qwensploit V2 27B 127.0.0.1:8193 ctx 32768 MTP on (~28,9 tok/s).
- Konteks agent auto-compact; hasil tool ke prompt cap 4000 char.

## Kali MCP (container lu-kali, API 127.0.0.1:5000 saja, tanpa auth)
- 12 tool: server_health, nmap_scan, gobuster_scan, dirb_scan,
  nikto_scan, wpscan_analyze, enum4linux_scan (read-only, ikut
  auto-approve); sqlmap_scan, hydra_attack, john_crack, metasploit_run,
  execute_command (intrusif, selalu approval).
- nmap_scan scan_type = FLAG nmap: "-sV" service/version, "-sT" tcp,
  "-sU" udp, "-sn" ping. Bukan kata "service". Contoh:
  {"target":"127.0.0.1","scan_type":"-sV","ports":"5000"}.
  --script=vuln sangat lambat, sering timeout. /work container =
  agent-workspace/kali-work. Metasploit tanpa DB; WPScan tanpa API token.

## Quirk terbukti
- web_search: Bing primer. DuckDuckGo kena filter TLS lokal your-server
  (sertifikat self-signed) — jangan retry DDG berulang.
- Scanner/login via exec = bypass terlarang; selalu approval, pakai
  kali_mcp. Exec normal (dig, curl -I, openssl s_client) tetap auto.
