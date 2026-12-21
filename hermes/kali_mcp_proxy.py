#!/usr/bin/env python3
"""Stdio MCP proxy: Hermes (container) -> Kali tools API (127.0.0.1:5000).

The real MCP bridge (mcp-server) lives inside the lu-kali container and
needs docker exec, which we do not grant Hermes. This proxy speaks MCP
JSON-RPC over stdio and forwards tool calls to the same localhost-only
Kali REST API the bridge uses. KALI_TOOLS env selects the exposed subset
so Hermes can register read-only tools as trust:full and intrusive
tools as trust:untrusted (approval on every call).
"""
import json
import os
import sys
import urllib.request

API = os.environ.get("KALI_API", "http://127.0.0.1:5000").rstrip("/")
# Agent-langsung (tanpa MCP) mode: LU Web writes this flag in the
# Hermes data dir for the duration of a direct-mode run (Hermes runs
# are serialized in LU Web, so the flag cannot race). While present,
# tools/list is empty and every tools/call is denied at the proxy.
DENY_FLAG = os.environ.get("KALI_DENY_FLAG", "/opt/data/.kali_mcp_disabled")


def kali_disabled():
    return os.path.exists(DENY_FLAG)
SUBSET = [t.strip() for t in os.environ.get("KALI_TOOLS", "").split(",") if t.strip()]

S = lambda props, req: {"type": "object", "properties": props, "required": req}
STR = {"type": "string"}

TOOLS = {
    "server_health": ("Check Kali tools API health", S({}, []), "health", True),
    "nmap_scan": ("Nmap scan. scan_type is an nmap flag like -sV/-sT/-sU/-sn, never a word like 'service'",
                  S({"target": STR, "scan_type": STR, "ports": STR, "additional_args": STR}, ["target"]),
                  "api/tools/nmap", True),
    "gobuster_scan": ("Gobuster directory/DNS brute force",
                      S({"url": STR, "mode": STR, "wordlist": STR, "additional_args": STR}, ["url"]),
                      "api/tools/gobuster", True),
    "dirb_scan": ("Dirb web content scan",
                  S({"url": STR, "wordlist": STR, "additional_args": STR}, ["url"]),
                  "api/tools/dirb", True),
    "nikto_scan": ("Nikto web server scan",
                   S({"target": STR, "additional_args": STR}, ["target"]),
                   "api/tools/nikto", True),
    "wpscan_analyze": ("WPScan WordPress analysis",
                       S({"url": STR, "additional_args": STR}, ["url"]),
                       "api/tools/wpscan", True),
    "enum4linux_scan": ("Enum4linux SMB enumeration",
                        S({"target": STR, "additional_args": STR}, ["target"]),
                        "api/tools/enum4linux", True),
    "sqlmap_scan": ("SQLMap SQL injection testing (intrusive)",
                    S({"url": STR, "data": STR, "additional_args": STR}, ["url"]),
                    "api/tools/sqlmap", False),
    "metasploit_run": ("Run a Metasploit module (intrusive)",
                       S({"module": STR, "options": {"type": "object"}}, ["module"]),
                       "api/tools/metasploit", False),
    "hydra_attack": ("Hydra credential brute force (intrusive)",
                     S({"target": STR, "service": STR, "username": STR, "username_file": STR,
                        "password": STR, "password_file": STR, "additional_args": STR}, ["target", "service"]),
                     "api/tools/hydra", False),
    "john_crack": ("John the Ripper hash cracking (intrusive)",
                   S({"hash_file": STR, "format": STR, "wordlist": STR, "additional_args": STR}, ["hash_file"]),
                   "api/tools/john", False),
    "execute_command": ("Execute a shell command inside the lu-kali container (intrusive)",
                        S({"command": STR}, ["command"]), "api/command", False),
}

EXPOSED = [t for t in TOOLS if not SUBSET or t in SUBSET]


def call_tool(name, args):
    desc, schema, endpoint, readonly = TOOLS[name]
    if endpoint == "health":
        req = urllib.request.Request(f"{API}/health", method="GET")
    else:
        req = urllib.request.Request(
            f"{API}/{endpoint}", data=json.dumps(args or {}).encode(),
            headers={"Content-Type": "application/json"}, method="POST")
    with urllib.request.urlopen(req, timeout=600) as resp:
        return resp.read().decode(errors="replace")


def main():
    out = sys.stdout
    for line in sys.stdin:
        line = line.strip()
        if not line:
            continue
        try:
            msg = json.loads(line)
        except Exception:
            continue
        method = msg.get("method", "")
        mid = msg.get("id")
        if mid is None:
            continue  # notification
        if method == "initialize":
            result = {"protocolVersion": (msg.get("params") or {}).get("protocolVersion", "2024-11-05"),
                      "capabilities": {"tools": {}},
                      "serverInfo": {"name": "lu-kali-proxy", "version": "1.0.0"}}
        elif method == "tools/list":
            result = {"tools": [] if kali_disabled() else [
                {"name": t, "description": TOOLS[t][0], "inputSchema": TOOLS[t][1],
                 "annotations": {"readOnlyHint": TOOLS[t][3]}}
                for t in EXPOSED]}
        elif method == "tools/call":
            params = msg.get("params") or {}
            name = params.get("name", "")
            if kali_disabled():
                result = {"content": [{"type": "text", "text":
                          "BLOCKED: mode Agent langsung (tanpa MCP) aktif sesi ini — "
                          "MCP/Kali Linux tidak tersedia. Kerjakan sendiri dengan "
                          "terminal/file/web/memory/skills Hermes."}],
                          "isError": True}
            elif name not in EXPOSED:
                result = {"content": [{"type": "text", "text": f"ERROR: tool {name} not exposed by this proxy"}],
                          "isError": True}
            else:
                try:
                    text = call_tool(name, params.get("arguments") or {})
                    result = {"content": [{"type": "text", "text": text[:12000]}], "isError": False}
                except Exception as e:
                    result = {"content": [{"type": "text", "text": f"ERROR kali api: {e}"}], "isError": True}
        elif method == "ping":
            result = {}
        else:
            out.write(json.dumps({"jsonrpc": "2.0", "id": mid,
                                  "error": {"code": -32601, "message": f"method not found: {method}"}}) + "\n")
            out.flush()
            continue
        out.write(json.dumps({"jsonrpc": "2.0", "id": mid, "result": result}) + "\n")
        out.flush()


if __name__ == "__main__":
    main()
