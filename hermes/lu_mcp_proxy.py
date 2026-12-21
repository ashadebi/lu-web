#!/usr/bin/env python3
"""Stdio MCP proxy: Hermes -> LU MCP HTTP server (DevOps/MikroTik).

Env: LU_MCP_URL (http://127.0.0.1:8643/mcp), LU_MCP_TOOLS subset,
LU_MCP_DENY_FLAG path (present = this MCP off for the run),
LU_MCP_TOKEN_FILE (default /opt/data/.lu_mcp_token).
Tools/list is fetched from the real Rust MCP server and filtered to
the subset, so Hermes trust read=full / write=untrusted stays honest.
"""
import json
import os
import sys
import urllib.request

URL = os.environ.get("LU_MCP_URL", "http://127.0.0.1:8643/mcp")
SUBSET = [t.strip() for t in os.environ.get("LU_MCP_TOOLS", "").split(",") if t.strip()]
DENY_FLAG = os.environ.get("LU_MCP_DENY_FLAG", "")
TOKEN_FILE = os.environ.get("LU_MCP_TOKEN_FILE", "/opt/data/.lu_mcp_token")
NAME = os.environ.get("LU_MCP_NAME", "lu-mcp")


def disabled():
    return bool(DENY_FLAG) and os.path.exists(DENY_FLAG)


def token():
    try:
        return open(TOKEN_FILE).read().strip()
    except Exception:
        return ""


def rpc(method, params):
    req = urllib.request.Request(
        URL, data=json.dumps({"jsonrpc": "2.0", "id": 1, "method": method,
                              "params": params}).encode(),
        headers={"Content-Type": "application/json",
                 "Authorization": f"Bearer {token()}"}, method="POST")
    with urllib.request.urlopen(req, timeout=180) as resp:
        return json.loads(resp.read().decode(errors="replace"))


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
            continue
        if method == "initialize":
            result = {"protocolVersion": (msg.get("params") or {}).get(
                          "protocolVersion", "2024-11-05"),
                      "capabilities": {"tools": {}},
                      "serverInfo": {"name": NAME, "version": "1.0.0"}}
        elif method == "tools/list":
            if disabled():
                result = {"tools": []}
            else:
                try:
                    tools = rpc("tools/list", {})["result"]["tools"]
                    if SUBSET:
                        tools = [t for t in tools if t["name"] in SUBSET]
                    result = {"tools": tools}
                except Exception as e:
                    result = {"tools": [], "error": str(e)}
        elif method == "tools/call":
            params = msg.get("params") or {}
            name = params.get("name", "")
            if disabled():
                result = {"content": [{"type": "text", "text":
                          f"BLOCKED: MCP {NAME} dimatikan sesi ini (toggle MCP). "
                          "Kerjakan sendiri dengan terminal/file/web/memory/skills."}],
                          "isError": True}
            elif SUBSET and name not in SUBSET:
                result = {"content": [{"type": "text",
                          "text": f"ERROR: tool {name} not exposed by this proxy"}],
                          "isError": True}
            else:
                try:
                    result = rpc("tools/call", params)["result"]
                except Exception as e:
                    result = {"content": [{"type": "text",
                              "text": f"ERROR {NAME} mcp: {e}"}], "isError": True}
        elif method == "ping":
            result = {}
        else:
            out.write(json.dumps({"jsonrpc": "2.0", "id": mid, "error": {
                "code": -32601, "message": f"method not found: {method}"}}) + "\n")
            out.flush()
            continue
        out.write(json.dumps({"jsonrpc": "2.0", "id": mid, "result": result}) + "\n")
        out.flush()


if __name__ == "__main__":
    main()
