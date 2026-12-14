import json, subprocess, sys, time, os
claude, cfg, mode, prompt = sys.argv[1], sys.argv[2], sys.argv[3], sys.argv[4]
extra = sys.argv[5:]
env = {"HOME": os.environ["HOME"], "PATH": os.environ["PATH"], "LANG": "C.UTF-8", "CLAUDE_CONFIG_DIR": cfg}
args = [claude, "-p", "--input-format", "stream-json", "--output-format", "stream-json", "--verbose",
    "--model", "haiku", "--safe-mode", "--permission-mode", mode, "--no-session-persistence"] + extra
p = subprocess.Popen(args, stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE, env=env,
    cwd=os.path.join(os.getcwd(), "allowed"), text=True)
p.stdin.write(json.dumps({"type":"user","message":{"role":"user","content":prompt}})+"\n"); p.stdin.flush()
decision = os.environ.get("DECIDE", "deny")
for line in p.stdout:
    e = json.loads(line); t = e["type"]
    if t == "system" and e.get("subtype") == "init":
        print("init: perm", e.get("permissionMode"), "sandbox", e.get("sandbox_enabled"), "tools", e.get("tools"))
    elif t == "control_request":
        print("CONTROL_REQUEST:", json.dumps(e)[:500])
        req = e["request"]
        if decision == "allow": resp = {"behavior": "allow", "updatedInput": req.get("input", {})}
        else: resp = {"behavior": "deny", "message": "Denied by Anuvox user"}
        p.stdin.write(json.dumps({"type":"control_response","response":{"subtype":"success","request_id":e["request_id"],"response":resp}})+"\n"); p.stdin.flush()
        print("  -> answered", decision)
    elif t == "assistant":
        for c in e["message"]["content"]:
            if c["type"] == "tool_use": print("tool_use:", c["name"], json.dumps(c["input"])[:200])
            elif c["type"] == "text": print("text:", c["text"][:300])
    elif t == "user":
        for c in e["message"]["content"] if isinstance(e["message"]["content"], list) else []:
            if c.get("type") == "tool_result": print("tool_result:", str(c.get("content"))[:250], "is_error=", c.get("is_error"))
    elif t == "result":
        print("result:", e.get("subtype"), "denials:", json.dumps(e.get("permission_denials"))[:400]); break
p.stdin.close(); p.wait(timeout=30); print("exit", p.returncode, p.stderr.read()[:300])
