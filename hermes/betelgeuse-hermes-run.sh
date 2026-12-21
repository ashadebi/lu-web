#!/bin/bash
# Qwen4-35B-A3B abliterated (Betelgeuse) for Hermes engine: ctx 65536
# (Hermes minimum 64000), localhost only. Anti-repetition sampling
# (2026-12-21, same profile as qwensploit-hermes): temp 0.6, top_p 0.95,
# top_k 20, min_p 0, repeat-penalty 1.05 (last 256), presence-penalty
# 0.5, DRY 0.8, reasoning budget 2048, max 6144 predicted tokens/turn,
# reasoning not preserved. Measured VRAM ~18.2/20.5GB at ctx 65536.
export TZ=Asia/Jakarta
export XDG_DATA_HOME=/media/RAID/betelgeuse-data
exec /opt/betelgeuse/bin/bel-server -m /opt/models/qwen4/Qwen4-35B-A3B-abliterated-UD-IQ4_XS-00001-of-00002.gguf \
 -c 65536 -t 32 --host 127.0.0.1 --port 8195 -fa on -ctk q4_0 -ctv q4_0 \
 -b 512 -ub 512 --moe-cache-mib 8192 --moe-cache-cpu-share 0 \
 --prefill-min-tokens 4096 --prefill-ubatch 2048 --n-cpu-moe 25 \
 -ot 'blk\.25\.ffn_(up|down)_exps\.weight=CPU,per_layer_token_embd\.weight=CPU' \
 --load-mode none --lazy-mode on --cache-ram 0 --no-warmup \
 --ple /opt/models/qwen4/Qwen4-35B-A3B-abliterated-UD-IQ4_XS-00002-of-00002.gguf \
 --spec-type draft-dflash2 -md /opt/models/qwen4/Qwen4-35B-A3B-DFlash2-MXFP4.gguf \
 -ngld 99 -ctkd bf16 -ctvd bf16 --spec-draft-n-ubatch 64 --spec-draft-n-max 7 \
 --spec-draft-n-min 1 --spec-draft-p-min 0 --spec-draft-adaptive --spec-verify batched --no-webui \
 --jinja --reasoning-effort low --reasoning-budget 2048 --no-reasoning-preserve \
 --temp 0.6 --top-p 0.95 --top-k 20 --min-p 0 --repeat-last-n 256 \
 --repeat-penalty 1.05 --presence-penalty 0.5 --dry-multiplier 0.8 \
 --dry-allowed-length 2 --dry-penalty-last-n 512 -n 6144 \
 --alias qwen4-35b-a3b-abliterated
