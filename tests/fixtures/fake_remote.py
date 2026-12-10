"""A remote MCP server with browser sign-in, for tests (standard library only).

Prints its port. Tokens from the first sign-in expire after a second, to test refreshing.
"""
import base64, hashlib, json, sys, urllib.parse
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

valid, challenges, counter = set(), {}, 0
TOOLS = [{"name": "get_thing", "description": "Get a thing", "inputSchema": {"type": "object"}}]


class Handler(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"

    def log_message(self, *a):
        pass

    def reply(self, code, body=None, headers=()):
        data = b"" if body is None else json.dumps(body).encode()
        self.send_response(code)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(data)))
        for k, v in headers:
            self.send_header(k, v)
        self.end_headers()
        self.wfile.write(data)

    def do_GET(self):
        url = urllib.parse.urlparse(self.path)
        if url.path.startswith("/.well-known/oauth-protected-resource"):
            self.reply(200, {"resource": BASE + "/mcp", "authorization_servers": [BASE], "scopes_supported": ["read"]})
        elif url.path.startswith("/.well-known/oauth-authorization-server"):
            self.reply(200, {"issuer": BASE, "authorization_endpoint": BASE + "/authorize", "token_endpoint": BASE + "/token",
                             "registration_endpoint": BASE + "/register", "response_types_supported": ["code"],
                             "grant_types_supported": ["authorization_code", "refresh_token"],
                             "code_challenge_methods_supported": ["S256"]})
        elif url.path == "/authorize":
            q = dict(urllib.parse.parse_qsl(url.query))
            assert q["client_id"] == "c1" and q["code_challenge_method"] == "S256", q
            challenges["abc"] = q["code_challenge"]
            back = q["redirect_uri"] + "?" + urllib.parse.urlencode({"code": "abc", "state": q["state"]})
            self.reply(302, headers=[("Location", back)])
        else:
            self.reply(404)

    def do_POST(self):
        global counter
        body = self.rfile.read(int(self.headers.get("Content-Length", 0)))
        if self.path == "/register":
            assert json.loads(body)["client_name"] == "gw"
            self.reply(201, {"client_id": "c1", "redirect_uris": json.loads(body)["redirect_uris"]})
        elif self.path == "/token":
            q = dict(urllib.parse.parse_qsl(body.decode()))
            if q["grant_type"] == "authorization_code":
                digest = hashlib.sha256(q["code_verifier"].encode()).digest()
                ok = challenges.pop(q["code"], None) == base64.urlsafe_b64encode(digest).rstrip(b"=").decode()
            else:
                ok = q["refresh_token"] == f"refresh-{counter}"
            if not ok:
                return self.reply(400, {"error": "invalid_grant"})
            counter += 1
            valid.clear()
            valid.add(f"access-{counter}")
            self.reply(200, {"access_token": f"access-{counter}", "token_type": "Bearer", "refresh_token": f"refresh-{counter}",
                             "expires_in": 1 if counter == 1 else 3600})
        elif self.path == "/mcp":
            token = self.headers.get("Authorization", "").removeprefix("Bearer ")
            if token not in valid:
                return self.reply(401, {}, [("WWW-Authenticate", f'Bearer resource_metadata="{BASE}/.well-known/oauth-protected-resource/mcp"')])
            m = json.loads(body)
            if "id" not in m:
                return self.reply(202)
            if m["method"] == "initialize":
                r = {"protocolVersion": "2025-06-18", "capabilities": {"tools": {}}, "serverInfo": {"name": "remote", "version": "1"}}
            elif m["method"] == "tools/list":
                r = {"tools": TOOLS}
            elif m["method"] == "tools/call":
                r = {"content": [{"type": "text", "text": f"used {token}"}]}
            else:
                return self.reply(200, {"jsonrpc": "2.0", "id": m["id"], "error": {"code": -32601, "message": "no such method"}})
            self.reply(200, {"jsonrpc": "2.0", "id": m["id"], "result": r})
        else:
            self.reply(404)


server = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
BASE = f"http://127.0.0.1:{server.server_address[1]}"
print(BASE, flush=True)
server.serve_forever()
