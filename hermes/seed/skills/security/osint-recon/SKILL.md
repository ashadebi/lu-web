---
name: osint-recon
description: "Memetakan jejak publik aset sendiri: domain, subdomain, sertifikat,"
version: 1.0.0
author: LU Web (the operator)
license: MIT
platforms: [linux]
metadata:
  hermes:
    tags: [security, lu-web]
---

# OSINT Recon (pasif, milik sendiri)

## Kapan dipakai
Memetakan jejak publik aset sendiri: domain, subdomain, sertifikat,
IP/ASN, kebocoran konfigurasi yang terindeks publik.

## Sumber pasif
1. DNS publik: A/AAAA/MX/TXT/SPF/DMARC/DKIM, subdomain dari
   certificate transparency (crt.sh), passive DNS bila ada.
2. Sertifikat: SAN mengungkap hostname internal yang bocor ke publik,
   sertifikat kedaluwarsa/lemah.
3. ASN/prefix: prefix milik sendiri, ROA/RPKI, IRR, looking glass.
4. Header/banner publik dan halaman login panel yang terekspos —
   catat keberadaannya, jangan coba login.
5. Repo publik milik sendiri: secret ter-commit, file konfigurasi,
   IP internal/hostname yang seharusnya tidak publik. Temuan secret:
   jangan echo nilainya, sarankan rotasi + bersihkan history.

## Batas keras
- Pasif = data yang memang publik. Dilarang: akses akun orang,
  social engineering, beli data bocor, doxxing individu, scraping
  yang melanggar ToS/layanan. Fokus aset the operator sendiri.
- Setiap klaim beri sumber + tanggal akses. Bedakan fakta vs inferensi,
  beri tingkat keyakinan (tinggi/sedang/rendah).
- Hostname/IP yang ditemukan tidak otomatis in-scope untuk scan aktif;
  scan aktif tetap butuh scope sesuai security-scope-and-rules.

## Bukti wajib
Sumber per temuan, query persis, timestamp WIB, dampak + perbaikan
(tutup exposure, rotasi, hapus dari publik).
