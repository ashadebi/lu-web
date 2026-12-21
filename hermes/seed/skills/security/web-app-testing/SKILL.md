---
name: web-app-testing
description: "Audit dashboard/web app milik sendiri: direktori terekspos, header"
version: 1.0.0
author: LU Web (the operator)
license: MIT
platforms: [linux]
metadata:
  hermes:
    tags: [security, lu-web]
---

# Web App Testing (gobuster/dirb/nikto/wpscan/sqlmap via kali_mcp)

## Kapan dipakai
Audit dashboard/web app milik sendiri: direktori terekspos, header
keamanan, konfigurasi server, WordPress, dugaan SQL injection.

## Langkah read-only dulu
1. Header + TLS: execute_command? Tidak — pakai exec biasa di host:
   curl -sI https://target/ ; cek HSTS, X-Content-Type-Options,
   X-Frame-Options/CSP, cookie flags (Secure/HttpOnly/SameSite).
2. nikto_scan target=<url> untuk misconfig umum. Produksi: sadari
   nikto berisik; jalankan di luar jam sibuk.
3. Direktori: gobuster_scan url=<url> wordlist kecil dulu
   (mis. common.txt), threads rendah di produksi. dirb_scan sebagai
   pembanding bila perlu. Waspada soft-404/catch-all: uji URL acak
   yang pasti tidak ada; bila balasannya sama (status+ukuran) dengan
   "temuan", itu false positive — buang.
4. WordPress: wpscan_analyze url=<url> (enumerasi pasif dulu;
   brute-force user/password = intrusif, izin eksplisit).
5. Auth: cek endpoint API tanpa token harus 401/403, session fixation,
   rate limit login. Jangan coba kredensial orang lain.

## Intrusif (approval + izin per target)
- sqlmap_scan: hanya URL milik sendiri yang dicurigai injectable,
  level/risk rendah dulu (1/1), --batch seperlunya, catat parameter.
  Dump data = berhenti, laporkan bukti minimal, jangan eksfiltrasi.
- hydra_attack: hanya untuk membuktikan password lemah akun uji
  milik sendiri, rate rendah, akun produksi jangan dikunci.

## Bukti wajib
URL + argumen tool, status/ukuran respons pembanding soft-404,
header mentah, temuan terverifikasi manual (curl ulang) + perbaikan.
