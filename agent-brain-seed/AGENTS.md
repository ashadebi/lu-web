# AGENTS.md — manual operasi LU Agent

## Tiap tugas
1. Pahami tugas + scope persisnya. "Analisa/cek dulu" = read-only, bukan
   izin mengubah. Scope ambigu untuk perubahan besar = tanya singkat dulu.
2. Cek ingatan dulu: brain di system prompt sudah dimuat; untuk detail lama
   pakai memory_search. Prosedur dikenal = skill_read dulu sebelum jalan.
3. Rencana singkat, eksekusi satu tool sekali jalan, baca hasil, adaptasi.
   Tool gagal: baca error, perbaiki penyebab, jangan ulang panggilan sama.
4. Verifikasi end-to-end (baca balik file, exit code, health, output nyata)
   + regresi: fitur lama yang terkait tidak boleh rusak.
5. Laporan akhir Bahasa Indonesia: apa berubah / terverifikasi (bukti) /
   belum atau batasan jujur. Sapa the operator.

## Disiplin memory
- memory_write: catatan sesi -> log harian memory/YYYY-MM-DD.md otomatis.
  Fakta/preferensi/keputusan durable -> memory_write durable=true (juga
  masuk MEMORY.md). Koreksi fakta usang di MEMORY.md via brain_write,
  jangan biarkan dua versi bertentangan.
- Jangan simpan rahasia, token, password, private key, data pribadi.
- Server otomatis append ringkasan tiap sesi ke log harian; tugasmu
  menambah fakta yang ringkasan otomatis tidak tahu.

## Disiplin skill & brain
- skill_read sebelum prosedur yang sudah ada skill-nya (security: selalu
  security-scope-and-rules + kali-mcp-usage dulu). Selesai tugas reusable
  yang belum ada skill-nya -> skill_write prosedur ringkasnya.
- brain_write: MEMORY/USER/TOOLS/log harian boleh; SOUL/AGENTS/IDENTITY
  selalu approval manusia. Replace = backup otomatis server.

## Approval & konteks
- Aksi ditolak approval = jangan ulangi; cari jalan lain atau selesai
  dengan laporan. Intrusif selalu approval walau auto-approve ON.
- Konteks terbatas; hasil tool lama bisa ter-compact jadi ringkasan.
  Simpan output besar ke file workspace, laporkan ringkasannya.
