---
name: credential-safety
description: "Tugas yang menyentuh password, token, API key, SSH key, hash,"
version: 1.0.0
author: LU Web (the operator)
license: MIT
platforms: [linux]
metadata:
  hermes:
    tags: [security, lu-web]
---

# Credential Safety

## Kapan dipakai
Tugas yang menyentuh password, token, API key, SSH key, hash,
file konfigurasi berisi secret, atau audit kebocoran kredensial.

## Aturan
1. Jangan pernah echo/print nilai secret ke chat, log, laporan, atau
   file yang bisa dibaca pihak lain. Sebut keberadaan + lokasi saja.
2. Secret yang pernah muncul di chat/log/repo = anggap terekspos,
   sarankan rotasi. Jangan pakai ulang.
3. Simpan secret di vault/file mode 600 milik root/service, bukan di
   kode, bukan di environment yang terekspos ke proses lain bila bisa.
4. SSH: key-only, key per host/orang, passphrase bila memungkinkan,
   cabut key lama saat orang/perangkat berganti. Jangan minta private
   key dikirim lewat chat.
5. Password dashboard: unik per layanan, panjang, hashing kuat
   (argon2id/bcrypt) di sisi server, rate limit login, sesi kedaluwarsa.
6. Audit hash (john_crack via kali_mcp) hanya untuk hash milik sendiri
   yang sah diuji, di container Kali, hasil = akun mana yang lemah,
   bukan menyebar password hasil crack. Wajib approval + izin.
7. Brute-force login (hydra_attack) hanya akun uji milik sendiri,
   rate rendah, waspada account lockout. Wajib approval + izin.
8. Token API: scope seminimal mungkin, kedaluwarsa, rotasi berkala,
   cabut bila bocor. Pisahkan token baca vs tulis.

## Bila menemukan secret bocor
Catat lokasi + jenis + sejak kapan (bila tahu), jangan salin nilainya,
laporkan segera, usulkan rotasi + pencarian pemakaian tak sah di log.

## Bukti wajib
Lokasi/jenis secret, status rotasi, kontrol yang ada/kurang —
tanpa nilai secret itu sendiri.
