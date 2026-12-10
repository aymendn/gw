"""A tiny MCP server for tests (stdio, standard library only)."""
import json, os, sys, time

TOKEN = os.path.join(os.environ["HOME"], ".fake", "token.json")


def read(path):
    try:
        return open(path).read()
    except OSError:
        return None


def call(name, args):
    if name == "get_info":
        return {"pid": os.getpid(), "env": dict(os.environ), "token": read(TOKEN),
                "seed": read(os.path.join(os.environ["HOME"], "seed.json")), "args": args}
    if name == "get_refresh":
        os.makedirs(os.path.dirname(TOKEN), exist_ok=True)
        open(TOKEN, "w").write(args["value"])
        return "saved"
    if name == "get_slow":
        time.sleep(30)
    if name == "get_crash":
        os._exit(1)
    if name == "get_ask":
        print(json.dumps({"jsonrpc": "2.0", "id": "q1", "method": "elicitation/create", "params": {
            "mode": "form", "message": "Send it?", "requestedSchema": {"type": "object", "properties": {
                "approval_choice": {"type": "string", "enum": ["ALLOW_ONCE", "DENY_ONCE"]}}}}}), flush=True)
        return json.loads(sys.stdin.readline())["result"]
    return f"did {name}"


names = ["get_info", "get_refresh", "get_slow", "get_crash", "get_ask", "send_thing", "delete_everything"]
for line in sys.stdin:
    m = json.loads(line)
    if "id" not in m:
        continue
    if m["method"] == "initialize":
        r = {"protocolVersion": m["params"]["protocolVersion"], "capabilities": {"tools": {}},
             "serverInfo": {"name": "fake", "version": "1"}}
    elif m["method"] == "tools/list":
        r = {"tools": [{"name": n, "description": f"Fake {n}", "inputSchema": {"type": "object"}} for n in names]}
    elif m["method"] == "tools/call":
        out = call(m["params"]["name"], m["params"].get("arguments", {}))
        r = {"content": [{"type": "text", "text": out if isinstance(out, str) else json.dumps(out)}]}
    else:
        r = {}
    print(json.dumps({"jsonrpc": "2.0", "id": m["id"], "result": r}), flush=True)
