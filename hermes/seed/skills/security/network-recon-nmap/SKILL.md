---
name: network-recon-nmap
description: "Memetakan port/service host milik sendiri / in-scope, verifikasi"
version: 1.0.0
author: LU Web (the operator)
license: MIT
platforms: [linux]
metadata:
  hermes:
    tags: [security, lu-web]
---

# Network Recon (nmap via kali_mcp)

## Kapan dipakai
Memetakan port/service host milik sendiri / in-scope, verifikasi
firewall/ACL, cek service yang tidak sengaja terekspos.

## Langkah
1. Baca security-scope-and-rules. Pastikan target + jendela disepakati.
2. kali_mcp server_health dulu.
3. Discovery ringan: nmap_scan target=<host> scan_type="-sn" (host discovery)
   untuk range kecil milik sendiri saja.
4. Port scan fokus: scan_type="-sV" ports="22,53,80,443,8080,8443"
   sesuaikan service yang dicari. Produksi: tambah additional_args
   "--max-rate 100 -T2" agar lembut.
5. UDP hanya bila perlu (DNS/SNMP): scan_type="-sU" ports="53,161"
   additional_args="--max-rate 50". UDP lambat, jangan full range.
6. Script NSE aman: additional_args="--script banner,http-title,ssl-cert"
   untuk banner/TLS. Hindari script vuln agresif di produksi tanpa izin.
7. Bandingkan hasil dengan yang seharusnya terbuka. Port tak dikenal =
   identifikasi proses/pemiliknya sebelum menyimpulkan temuan.

## Batas
- Jangan scan range publik besar / milik pihak lain.
- -A, -sC penuh, dan timing -T4/-T5 hanya di lab atau atas izin.
- Hasil "filtered" bukan bukti aman; catat dari sisi mana scan dilakukan
  (LAN vs publik beda hasil karena ACL/firewall).

## Bukti wajib
Perintah/argumen persis, daftar port+service+versi, perbedaan dari
ekspektasi, rekomendasi tutup/batasi ACL per port.
