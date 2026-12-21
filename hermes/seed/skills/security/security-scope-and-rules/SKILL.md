---
name: security-scope-and-rules
description: "Setiap tugas audit/pentest/recon/scanning, sebelum tool pertama dijalankan."
version: 1.0.0
author: LU Web (the operator)
license: MIT
platforms: [linux]
metadata:
  hermes:
    tags: [security, lu-web]
---

# Security Scope & Rules (WAJIB dibaca sebelum tugas security apa pun)

## Kapan dipakai
Setiap tugas audit/pentest/recon/scanning, sebelum tool pertama dijalankan.

## Aturan keras
1. Target HANYA sistem milik the operator sendiri (host/lab/dashboard ISP-nya)
   atau target yang dia sebut eksplisit in-scope untuk tugas ini.
   Scope tidak disebut = tanya dulu, jangan jalankan apa pun.
2. Mulai read-only/non-destruktif: discovery, banner/versi, TLS, header,
   konfigurasi, template vuln yang aman.
3. Tulis data, brute-force, eksploitasi, atau teknik yang bisa mengganggu
   layanan = wajib izin eksplisit the operator per target + per teknik.
   Di LU Web ini tercermin di approval gate tool intrusif Kali
   (sqlmap_scan, hydra_attack, john_crack, metasploit_run, execute_command).
4. Produksi ISP (router, DNS, dashboard dengan user nyata): rate rendah,
   timing di luar jam sibuk bila memungkinkan. Mesin lab/test bebas.
5. Temuan wajib bukti: tool, perintah/kelas perintah, potongan output,
   host:port terdampak, dampak nyata di setup ini, saran perbaikan konkret.
   Output scanner saja = lead, bukan temuan. Verifikasi manual dulu.
6. Jangan overclaim severity. Data publik terekspos = information
   disclosure, bukan "critical breach". Ukur dampak dari bukti.
7. Kredensial yang ditemukan: jangan pernah echo nilainya, jangan simpan.
   Laporkan keberadaan + lokasi, sarankan rotasi.
8. Backup sebelum mengubah host the operator, edit minimal, verifikasi
   end-to-end. "Analisa/cek dulu" = read-only, bukan izin mengubah.

## Alur kerja standar
1. Scope: daftar target, jendela waktu, kedalaman (surface vs deep) — satu baris.
2. Peta permukaan: DNS, port/service, TLS, header HTTP, panel/API terekspos, versi.
3. Cek vuln dikenal: cocokkan versi dengan CVE, template scan aman.
4. Review konfigurasi: auth dashboard/API, default creds, ACL vs firewall
   (dua lapis berbeda — cek dua-duanya), rate limit, debug endpoint,
   directory listing, file backup.
5. Verifikasi temuan dengan metode kedua bila murah.
6. Laporan Bahasa Indonesia ringkas: yang dicek, temuan per severity +
   bukti, yang bersih, yang tidak dicek + alasannya, perbaikan prioritas.
7. Fix + retest hanya atas perintah the operator.

## Bukti wajib dicatat
- Target + scope yang disepakati, waktu mulai/selesai (WIB).
- Setiap tool + argumen persis (tanpa secret), output relevan.
- Temuan: bukti mentah + verifikasi + dampak + perbaikan.
- Yang tidak terverifikasi dinyatakan apa adanya, jangan diklaim aman.
