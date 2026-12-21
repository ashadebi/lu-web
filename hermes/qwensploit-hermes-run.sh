#!/bin/bash
# Qwensploit for Hermes engine: ctx 65536 (Hermes minimum), no vision
# projector (mmproj + 64K KV OOMs on 20GB VRAM; measured 19.5/20.5GB).
# Localhost only; LU Web Hermes gateway is the only client.
#
# Anti-repetition sampling (2026-12-21): a Hermes run looped in
# reasoning for 15,547 generated tokens until Hermes cut the stream
# ("Response Stopped — Repetition Detected"). Defaults were temp 0.80 /
# top_p 0.95 / top_k 40 / repeat-penalty 1.0 (disabled) / predict -1
# (unlimited) / reasoning unrestricted+preserved. Now: temp 0.6,
# top_p 0.95, top_k 20, min_p 0, repeat-penalty 1.05 (last 256),
# presence-penalty 0.5, DRY 0.8, reasoning budget 2048 tokens,
# max 6144 predicted tokens per turn, reasoning not preserved.
exec /opt/muse-glimmer/bin/llama-server -m /opt/models/qwensploit-v2-27b/xtools-at_Qwensploit-V2-27B-CyberSecurity-Qwen3.8-IQ4_XS.gguf --jinja -ngl 99 -c 65536 -np 1 -fa on --reasoning-effort low --reasoning-budget 2048 --no-reasoning-preserve --spec-type draft-mtp --temp 0.6 --top-p 0.95 --top-k 20 --min-p 0 --repeat-last-n 256 --repeat-penalty 1.05 --presence-penalty 0.5 --dry-multiplier 0.8 --dry-allowed-length 2 --dry-penalty-last-n 512 -n 6144 --host 127.0.0.1 --port 8194 --alias qwensploit-v2-27b-cybersecurity
