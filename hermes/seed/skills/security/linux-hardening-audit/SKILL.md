---
name: linux-hardening-audit
description: "Audit host Linux milik sendiri (your-server, guest lab, server layanan):"
version: 1.0.0
author: LU Web (the operator)
license: MIT
platforms: [linux]
metadata:
  hermes:
    tags: [security, lu-web]
---

# Linux Hardening Audit

## Kapan dipakai
Audit host Linux milik sendiri (your-server, guest lab, server layanan):
SSH, user, service terekspos, patch, container, file permission.

## Checklist read-only
1. Identitas: hostname, OS/kernel versi, uptime, timezone WIB.
2. Patch: paket keamanan tertunda, kernel vs CVE yang relevan,
   reboot pending. Laporkan versi persis, jangan klaim aman dari ingatan.
3. SSH: port, PermitRootLogin, PasswordAuthentication, key-only?,
   fail2ban/CrowdSec aktif, authorized_keys siapa saja (tanpa isi key).
4. User: UID 0 selain root, user dengan shell, sudoers, akun dormant.
5. Service: ss -tlnp — yang bind 0.0.0.0 harus memang disengaja;
   dashboard internal harus LAN/localhost + auth. Bandingkan dengan
   firewall (ufw/nft) — dua lapis, cek dua-duanya.
6. File: SUID/SGID tak wajar, world-writable di path sistem,
   cron/timer tak dikenal, systemd unit baru.
7. Container: privileged?, docker socket terpasang?, port publish
   ke 0.0.0.0?, image lama/CVE, secret di env yang terekspos.
8. Log: auth log gagal login beruntun, journal error service kunci.
9. Backup: ada, terakhir kapan, restore pernah diuji? Belum diuji =
   nyatakan belum terbukti.

## Batas
Audit = read-only. Perbaikan (patch, ubah config, restart) hanya atas
perintah, backup dulu, edit minimal, verifikasi end-to-end.
Jangan baca/echo isi file secret, private key, atau token.

## Bukti wajib
Perintah + output ringkas per item, status lulus/gagal/belum dicek,
prioritas perbaikan berdasarkan eksposur nyata.
