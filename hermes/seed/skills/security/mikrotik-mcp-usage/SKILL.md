---
name: mikrotik-mcp-usage
description: "MCP mikrotik-mcp-usage untuk LU Agent"
version: 1.0.0
author: LU Web (the operator)
license: MIT
platforms: [linux]
metadata:
  hermes:
    tags: [devops, mikrotik, lu-web]
---

# MikroTik MCP Usage (tool mikrotik_mcp)

## Kapan dipakai
Tugas RouterOS: interface, IP, route, BGP, firewall, DHCP, neighbor,
log, ping dari router, wireless, queue. Baca skill ini dulu.

## Cara kerja
`mikrotik_mcp {tool, arguments:{device, ...}}` ke MCP Rust lokal
127.0.0.1:8644, transport RouterOS REST. Device dikonfigurasi kawan
the operator di panel MikroTik LU Web; password terenkripsi, tidak pernah
dikembalikan tool. Selalu `device_list` dulu untuk nama device valid.
Device kosong = minta the operator tambah device di panel, jangan tebak
kredensial dari mana pun.

Read (auto): device_list, system_resource, interfaces, ip_addresses,
routes, bgp_sessions, firewall_filter, firewall_nat, dhcp_leases,
neighbors, router_logs {tail}, ping_from_router {address, count<=10},
wireless_registrations, queues.

Write (SELALU approval manusia, target persis):
- interface_set_disabled {interface, disabled}
- firewall_rule_set_disabled {table: filter|nat, id (.id dari read), disabled}
- address_list_add {list, address, comment}
- address_list_remove {list, address}
Tidak ada delete rule, reboot, reset, factory di MCP ini.

## Aturan
1. Read-only dulu, verifikasi kepemilikan/scope device sebelum write.
2. Sebelum write: baca state sekarang (interfaces/firewall_filter),
   sebut .id/nama persis di argumen approval.
3. Sesudah write: baca ulang state untuk bukti, laporkan apa berubah.
4. BGP/route: laporkan sesi established vs tidak apa adanya, jangan
   overclaim penyebab tanpa bukti log.
