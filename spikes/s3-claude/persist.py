import json, subprocess, sys, time, os
claude, cfg = sys.argv[1], sys.argv[2]
schema = open("/tmp/anuvox-s3/schema.json").read()
env = {"HOME": os.environ["HOME"], "PATH": os.environ["PATH"], "LANG": "C.UTF-8", "CLAUDE_CONFIG_DIR": cfg}
t0 = time.time()
p = subprocess.Popen([claude, "-p", "--input-format", "stream-json", "--output-format", "stream-json", "--verbose",
    "--model", "haiku", "--safe-mode", "--tools", "", "--permission-mode", "dontAsk", "--permission-prompts", "none",
    "--no-session-persistence", "--system-prompt", "You are a film dubbing translator.", "--json-schema", schema],
    stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE, env=env, cwd="/tmp/anuvox-s3", text=True)
def send(text):
    p.stdin.write(json.dumps({"type":"user","message":{"role":"user","content":text}})+"\n"); p.stdin.flush()
def until_result():
    for line in p.stdout:
        e = json.loads(line)
        if e["type"] == "result": return e
        if e["type"] == "system" and e.get("subtype") == "init": print(f"  init at {time.time()-t0:.2f}s")
batches = ['Translate to Hindi: <transcript>{"id":1,"text":"Bonjour, comment allez-vous ?"}</transcript>',
           'Translate to Hindi: <transcript>{"id":2,"text":"Je suis très fatigué ce soir."}</transcript>',
           'Translate to English: <transcript>{"id":3,"text":"On se voit demain matin."}</transcript>']
for b in batches:
    s = time.time(); send(b); r = until_result()
    print(f"turn wall={time.time()-s:.2f}s api={r['duration_api_ms']}ms turns={r['num_turns']} so={json.dumps(r.get('structured_output'),ensure_ascii=False)}")
p.stdin.close(); p.wait(timeout=30)
print("exit", p.returncode, "total", f"{time.time()-t0:.2f}s"); print("stderr:", p.stderr.read()[:300])
