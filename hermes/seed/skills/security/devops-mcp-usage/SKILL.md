---
name: devops-mcp-usage
description: "MCP devops-mcp-usage untuk LU Agent"
version: 1.0.0
author: LU Web (the operator)
license: MIT
platforms: [linux]
metadata:
  hermes:
    tags: [devops, mikrotik, lu-web]
---

# DevOps MCP Usage (tool devops_mcp)

## Kapan dipakai
Tugas infra your-server: docker, systemd service, port, disk, HTTP/DNS, SSL cert,
webserver nginx. Baca skill ini dulu; devops_tools hanya untuk cek ulang.

## Cara kerja
`devops_mcp {tool, arguments}` ke MCP Rust lokal 127.0.0.1:8643.
Tidak ada shell bebas, delete, atau prune di MCP ini.

Read (auto, tanpa approval):
- docker_list {all} · docker_inspect {container} (env teredaksi)
- docker_logs {container, tail<=500} · docker_stats · docker_images
- docker_networks · docker_volumes
- service_status {service} · service_journal {service, tail}
- listening_ports · disk_usage
- http_check {url} · dns_check {host}
- ssl_check {host, port=443, server_name} — expiry hari, SAN, issuer, chain
- ssl_local_certs — sertifikat publik lokal saja, private key tidak dibaca
- webserver_status — nginx version/config test/vhost, apache/caddy ada/tidak
- webserver_error_log {tail}

Write (SELALU approval manusia, tampilkan target persis):
- docker_restart/docker_start/docker_stop {container}
- service_restart/service_reload {service} — service kritis ditolak
  (docker, ssh, lu-web, networking, MCP sendiri)
- webserver_reload {} — nginx -t dulu, config gagal = tidak reload

## Aturan
1. Diagnosis read-only dulu: status/logs/stats sebelum restart apa pun.
2. Restart hanya container/service yang disebut eksplisit; verifikasi
   sesudahnya (docker_list/service_status/http_check).
3. SSL: laporkan expiry_days apa adanya; <14 hari = peringatan.
4. Jangan overclaim: output MCP adalah bukti, sebut tool + hasil kunci.
