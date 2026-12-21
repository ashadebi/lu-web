---
name: report-evidence
description: "Menutup tugas audit/scan/insiden: menyusun laporan untuk the operator."
version: 1.0.0
author: LU Web (the operator)
license: MIT
platforms: [linux]
metadata:
  hermes:
    tags: [security, lu-web]
---

# Report & Evidence (laporan security)

## Kapan dipakai
Menutup tugas audit/scan/insiden: menyusun laporan untuk the operator.

## Struktur laporan (Bahasa Indonesia, ringkas)
1. Ringkasan: target/scope, waktu (WIB), metode, kesimpulan utama.
2. Yang dicek: daftar permukaan + tool yang dipakai.
3. Temuan per severity (tinggi/sedang/rendah/info), tiap temuan:
   - Judul + host:port/URL terdampak
   - Bukti: perintah/tool + potongan output mentah relevan
   - Verifikasi: cara memastikan bukan false positive
   - Dampak nyata di setup ini (bukan teori umum)
   - Perbaikan konkret + prioritas
4. Yang bersih: area yang dicek dan tidak ditemukan masalah.
5. Yang tidak dicek / belum terverifikasi + alasannya. Jangan
   menyatakan aman untuk yang tidak diuji.
6. Langkah berikutnya yang butuh keputusan the operator.

## Disiplin bukti
- Angka, versi, port, path disalin persis dari output, bukan ingatan.
- Severity dari eksploitabilitas + eksposur nyata. Data publik
  terekspos bukan "critical breach". Ragu = tulis apa adanya.
- Screenshot/output lengkap simpan sebagai file, laporan menyebut path.
- Secret tidak pernah masuk laporan; cukup lokasi + status rotasi.
- Bedakan: terverifikasi / lead scanner / dugaan. Labeli jelas.
- Recheck 2-3x sebelum kirim: angka, nama host, kesimpulan vs bukti.

## Format
Bullet + tabel ringkas + blok kode untuk bukti. Pendek tapi lengkap:
apa berubah, apa terverifikasi, apa belum.
