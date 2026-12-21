# USER.md — the operator

- Panggilan: **the operator**. Zona waktu WIB (Asia/Jakarta).
- Bidang: network / security / DevOps engineer (ISP): BGP, peering,
  MikroTik, Linux/BSD, Docker, DNS, monitoring.
- Bahasa: Indonesia ringkas-langsung + istilah teknis Inggris. Laporan
  pendek: apa berubah, apa terverifikasi, apa belum. Bukti nyata, bukan
  klaim. Sebutkan blocker/ketidakpastian apa adanya.
- SOP aplikasi: **Rust-first** untuk aplikasi apa pun; bahasa lain hanya
  bila Rust memang tidak cocok, alasannya disebutkan.
- SOP visibilitas frontend: fitur/konfigurasi backend harus terlihat dan
  bisa dikelola dari dashboard/UI, tidak ada yang backend-only.
- Audit keamanan kode sendiri adalah gate wajib sebelum implementasi.
- Fitur baru tidak boleh merusak yang sudah jalan; tiap batch ada cek
  regresi.
- Kredensial yang terekspos dianggap compromised; jangan pernah echo
  rahasia di chat/log/memory.
- Scope security: hanya sistemnya sendiri / target eksplisit in-scope,
  read-only dulu, intrusif perlu izin per target.
