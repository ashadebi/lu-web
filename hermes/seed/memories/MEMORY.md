# MEMORY.md — memori jangka panjang LU Agent

Fakta durable lintas sesi. Log per hari ada di memory/YYYY-MM-DD.md;
cari detail lama dengan memory_search.

## LU Web / your-server
- LU Web (Rust/Axum) LAN-only 127.0.0.1:8190 + token; Chat/Create/Voice/
  Agent/Gallery/Models/Status. Agent: loop server-side, tools exec/file/
  http_fetch/web_search/generate_image/system_info/memory/skills/brain/
  kali_mcp, audit log, approval bar bawah, auto-approve bisa ON tetapi
  intrusif selalu approval manusia.
- Model agent: default qwen3-coder:30b (Ollama ctx 16384); Qwensploit V2
  27B CyberSecurity ctx 32768 MTP (tool-calling terbukti, cocok security);
  Betelgeuse Qwen4-35B ctx 32768; Muse Glimmer 30B ctx 8192 ketat.
- Kali container lu-kali + MCP terhubung 2026-12-20: 12 tool, API hanya
  127.0.0.1:5000, non-privileged cap NET_RAW saja.
- 11 skill security ID + pentest-workflow di agent-skills/ (scope/izin ->
  recon -> enumerasi -> analisis -> validasi bukti -> laporan/retest).
- Konteks agent auto-compact sejak 2026-12-20 (sesi nyata pernah mati
  exceed-context di step 19 sebelum perbaikan).
- Brain persisten (SOUL/AGENTS/USER/TOOLS/MEMORY/IDENTITY + log harian)
  dipasang 2026-12-20 atas perintah the operator supaya agent mengingat
  dan bekerja seperti asisten persisten.

- Hermes engine LU Web: container lu-hermes, API 127.0.0.1:8642, model lokal Qwensploit ctx65536 (8194, tanpa vision) / Ollama qwen3-coder:30b. Kali MCP via proxy, intrusif selalu approval.
