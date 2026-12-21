# LU Web — Kali MCP container

Deployed on your-server at `/opt/lu-kali/` (Dockerfile + docker-compose.yml,
identical copies of this folder). Container `lu-kali`, image `lu-kali:latest`.

- API server (main process): `kali-server-mcp --ip 0.0.0.0 --port 5000`
  inside the container, published on the host as `127.0.0.1:5000` only.
  The Flask API has **no auth** — never publish it wider than localhost.
  Health: `curl http://127.0.0.1:5000/health`
- MCP stdio bridge (on demand, per session):
  `docker exec -i lu-kali mcp-server --server http://localhost:5000`
  (`--timeout 300` default). Tools: nmap_scan, gobuster_scan, dirb_scan,
  nikto_scan, sqlmap_scan, metasploit_run, hydra_attack, john_crack,
  wpscan_analyze, enum4linux_scan, server_health, execute_command.
- Work volume: host `/opt/lu-web/agent-workspace/kali-work` → `/work`.
- Hardening: not privileged, `cap_drop: ALL` + `cap_add: NET_RAW` only
  (proven required for nmap `-sV` raw socket; nmap file capabilities are
  stripped in the Dockerfile so NET_ADMIN is not needed),
  `no-new-privileges:true`, no Docker socket, dedicated bridge network
  `lu-kali-net`, CPU 8 / RAM 16 GiB, TZ Asia/Jakarta,
  restart unless-stopped.
- Known upstream bug: `GET /mcp/capabilities` returns 500
  (view returns None). The MCP bridge does not use it; `/health` and
  `/api/tools/*` work.
- Rebuild/redeploy: `cd /opt/lu-kali && docker compose build && docker compose up -d`
