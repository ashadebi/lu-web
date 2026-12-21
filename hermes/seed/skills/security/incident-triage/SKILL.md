---
name: incident-triage
description: "Dugaan kompromi, service aneh, traffic mencurigakan, akun tak dikenal,"
version: 1.0.0
author: LU Web (the operator)
license: MIT
platforms: [linux]
metadata:
  hermes:
    tags: [security, lu-web]
---

# Incident Triage (Linux & layanan)

## Kapan dipakai
Dugaan kompromi, service aneh, traffic mencurigakan, akun tak dikenal,
proses asing, atau alert CrowdSec/FlowScope/Cegatan.

## Prinsip
Tenang, baca dulu, jangan hapus bukti. Catat waktu (WIB) tiap temuan.
Jangan matikan/restart service sebelum state tercatat, kecuali
kerusakan sedang berjalan dan the operator memerintahkan.

## Triase read-only
1. Proses: ps auxf — proses asing, nama menyerupai kernel thread,
   binary dari /tmp atau memfd, CPU mining.
2. Jaringan: ss -tnp koneksi keluar asing, listening port baru,
   DNS query aneh (Cegatan/FlowScope bila tersedia).
3. Persistensi: cron, systemd unit/timer baru, authorized_keys baru,
   user baru, SUID baru, modul kernel tak dikenal.
4. Log: auth (login sukses asing), journal sekitar waktu kejadian,
   log web (request mencurigakan, upload, 403/500 burst).
5. File: file berubah baru-baru ini di path sistem/webroot
   (find -mtime -2), webshell pattern — baca, jangan eksekusi.
6. Container: container tak dikenal, image berubah, socket abuse.

## Keputusan
- Pisahkan fakta terverifikasi vs dugaan. Satu indikator lemah bukan
  vonis kompromi; cari korelasi minimal dua sumber.
- Bila kompromi terbukti: isolasi (firewall/putus jaringan) atas
  persetujuan, snapshot/backup bukti, rotasi kredensial terdampak,
  rebuild dari sumber bersih lebih aman daripada "membersihkan".
- Laporkan: timeline, IOC (IP/domain/hash/path), dampak, yang belum
  diketahui, langkah berikutnya. Jangan klaim bersih tanpa bukti.

## Batas
Tidak menghapus log/file, tidak menjalankan binary mencurigakan,
tidak menghubungi C2. Tindakan destruktif hanya atas perintah.
