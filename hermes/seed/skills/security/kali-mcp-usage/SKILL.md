---
name: kali-mcp-usage
description: "Tugas security yang butuh tool Kali: scan port/web, enumerasi, audit"
version: 1.0.0
author: LU Web (the operator)
license: MIT
platforms: [linux]
metadata:
  hermes:
    tags: [security, lu-web]
---

# Kali MCP Usage (tool kali_mcp di LU Agent)

## Kapan dipakai
Tugas security yang butuh tool Kali: scan port/web, enumerasi, audit
password hash milik sendiri, dsb. Baca security-scope-and-rules dulu.
Format argumen persis ada di file ini — kali_tools TIDAK wajib
dipanggil tiap sesi (outputnya ringkas, hanya untuk cek ulang).

## Cara kerja
Tool `kali_mcp` meneruskan panggilan ke MCP server Kali di container
`lu-kali` (API hanya 127.0.0.1:5000 di host, tidak pernah publik).
Parameter: `tool` (nama tool) + `arguments` (object sesuai tool).
File kerja bersama: /work di container = agent-workspace/kali-work di host.
Simpan output besar ke /work, laporkan ringkasannya. Hasil tool yang
masuk konteks dibatasi 4000 char (head+tail) dan langkah lama
di-compact otomatis — jangan ulangi langkah yang sudah selesai.

## 12 tool + argumen persis (* = wajib)
Read-only scan (mengikuti auto-approve):
- server_health {} — cek API + tool tersedia. Selalu langkah pertama.
- nmap_scan {target*, scan_type, ports, additional_args}
  scan_type adalah FLAG nmap, bukan kata: "-sV" service/version
  (default), "-sT" tcp connect, "-sU" udp, "-sn" ping/host discovery.
  Contoh benar: {"target":"127.0.0.1","scan_type":"-sV","ports":"5000"}
  Kata "service"/"version"/"tcp"/"udp"/"ping" dinormalisasi server,
  tapi tulis flag-nya langsung. JANGAN additional_args "--script=vuln"
  (sangat lambat, terbukti timeout) kecuali target kecil + timeout_s
  besar + izin eksplisit.
- gobuster_scan {url*, mode="dir", wordlist, additional_args}
  wordlist default /usr/share/wordlists/dirb/common.txt.
- dirb_scan {url*, wordlist, additional_args}
- nikto_scan {target*, additional_args} target boleh URL.
- wpscan_analyze {url*, additional_args} tanpa API token.
- enum4linux_scan {target*, additional_args="-a"}
Intrusif (SELALU approval manusia, walau auto-approve ON):
- sqlmap_scan {url*, data, additional_args}
- hydra_attack {target*, service*, username, username_file,
  password, password_file, additional_args}
- john_crack {hash_file*, wordlist, format_type, additional_args}
  hash_file di /work, hanya hash milik sendiri.
- metasploit_run {module*, options{}} tanpa database PostgreSQL.
- execute_command {command*} shell DI DALAM container Kali saja.

## Batas
- Target di luar scope the operator = dilarang, walau tool-nya read-only.
- gobuster/dirb/nikto/wpscan tetap menghasilkan banyak request:
  di produksi pakai rate rendah / wordlist kecil, di luar jam sibuk.
- Scanner/login attempt lewat tool exec juga selalu approval —
  jangan bypass gate lewat exec, pakai kali_mcp.
- execute_command hanya di container, tapi tetap intrusif: tampilkan
  perintah persis di approval, jangan menyelipkan perintah lain.
- Jangan arahkan scan ke infrastruktur publik pihak ketiga, jangan
  scan range besar tanpa scope tertulis.
- web_search memakai Bing (DuckDuckGo terblokir TLS dari server ini);
  bila error, jangan retry berulang, lanjut tool lain.

## Bukti wajib
server_health di awal, tool + argumen persis tiap call, output relevan,
kesimpulan yang membedakan temuan terverifikasi vs lead scanner.
