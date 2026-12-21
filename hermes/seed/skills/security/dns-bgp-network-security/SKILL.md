---
name: dns-bgp-network-security
description: "Audit resolver DNS (Cegatan/dnsdist/Unbound), authoritative, filter"
version: 1.0.0
author: LU Web (the operator)
license: MIT
platforms: [linux]
metadata:
  hermes:
    tags: [security, lu-web]
---

# DNS & BGP Network Security (ISP)

## Kapan dipakai
Audit resolver DNS (Cegatan/dnsdist/Unbound), authoritative, filter
BGP, route leak, RPKI/IRR, exposure layanan jaringan ISP sendiri.

## DNS
1. Resolver terbuka? Dari luar ACL, query rekursif harus REFUSED.
   Bedakan lapis: firewall port terbuka != ACL resolver terbuka.
   Cek dua-duanya, verifikasi dari jaringan luar bila bisa.
2. Amplifikasi: ANY query, respons besar, rate limiting aktif?
   Uji lembut, jangan flood resolver sendiri.
3. DNSSEC: validasi aktif, DS/DNSKEY konsisten untuk zona sendiri.
4. AXFR: zone transfer hanya ke secondary yang sah; uji dari IP tak dikenal.
5. Cache poisoning posture: source port randomization, 0x20 bila ada.
6. Blocklist/filtering: pastikan domain uji terblokir dan domain sah
   tidak ikut terblokir (false positive dicatat).

## BGP
1. Sebelum usul perubahan filter: baca filter yang berjalan, pahami
   restriksi yang ada, jangan ganti chain lama dengan contoh prepend
   tanpa cek isi chain + output.network (risiko route leak).
2. RPKI: ROA valid untuk prefix sendiri, route origin validation di peer.
3. IRR route/route6 object ada dan cocok dengan yang diumumkan.
4. Prefix diumumkan = hanya milik sendiri/pelanggan sah; cek looking
   glass / RIS untuk kebocoran dan hijack.
5. Max-prefix, flap damping, dan filter bogon/martian di sesi peer.
6. Perubahan BGP = operasi produksi: scope eksplisit, backup konfigurasi,
   jendela maintenance, verifikasi sesi + tabel routing sesudahnya.

## Bukti wajib
Query/perintah persis + output, dari sisi jaringan mana diuji,
perbedaan ACL vs firewall, rekomendasi per temuan.
