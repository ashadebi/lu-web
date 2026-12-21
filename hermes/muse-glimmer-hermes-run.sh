#!/bin/bash
# Muse Glimmer 1.5 30B Uncensored IQ4_XS for Hermes engine: ctx 65536
# (Hermes minimum 64000), NO vision projector (mmproj is what filled
# VRAM at ctx 8192; without it ctx 65536 + q8_0 KV measured only
# ~15.0/20.5GB). Localhost only. Anti-repetition sampling (2026-12-21,
# same profile as qwensploit-hermes): temp 0.6, top_p 0.95, top_k 20,
# min_p 0, repeat-penalty 1.05 (last 256), presence-penalty 0.5,
# DRY 0.8, reasoning budget 2048, max 6144 predicted tokens/turn,
# reasoning not preserved.
export TZ=Asia/Jakarta
exec /opt/muse-glimmer/bin/llama-server \
 -m /opt/models/muse-glimmer-1.5-30b-uncensored/Muse-Glimmer-1.5-30B-Uncensored-IQ4_XS.gguf \
 --jinja -ngl 99 -c 65536 -np 1 -fa on -ctk q8_0 -ctv q8_0 \
 --reasoning-effort low --reasoning-budget 2048 --no-reasoning-preserve \
 --temp 0.6 --top-p 0.95 --top-k 20 --min-p 0 --repeat-last-n 256 \
 --repeat-penalty 1.05 --presence-penalty 0.5 --dry-multiplier 0.8 \
 --dry-allowed-length 2 --dry-penalty-last-n 512 -n 6144 \
 --host 127.0.0.1 --port 8196 --alias muse-glimmer-1.5-30b-uncensored
