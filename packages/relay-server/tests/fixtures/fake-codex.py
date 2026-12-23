#!/usr/bin/env python3
# A stand-in for `codex` in e2e.rs: one thread kept as a rollout in $CODEX_HOME, as codex keeps it, that a resume finds
# again. Answers each turn; "ask" raises an approval first, "limit" ends refused for the usage limit.
import glob, json, os, sys

if "--version" in sys.argv:
    print("codex-cli 0.179.0")
    sys.exit()
home, sid = os.environ["CODEX_HOME"], "019a0000-aaaa-7000-8000-000000000001"
path = home + "/sessions/2026/12/23/rollout-2026-12-23T10-00-00-" + sid + ".jsonl"
turns = 0

def say(m):
    print(json.dumps(m), flush=True)

def keep(kind, payload):
    with open(path, "a") as f:
        f.write(json.dumps({"timestamp": "2026-12-23T10:00:00.000Z", "type": kind, "payload": payload}) + "\n")

def end(status, error=None):
    say({"method": "turn/completed", "params": {"threadId": sid, "turn": {"id": "t%d" % turns, "status": status, "error": error}}})

for line in sys.stdin:
    m = json.loads(line)
    p, method = m.get("params") or {}, m.get("method")
    if method == "initialize":
        say({"id": m["id"], "result": {"userAgent": "relay/0.179.0"}})
    elif method == "skills/list":
        say({"id": m["id"], "result": {"data": []}})
    elif method == "account/read":
        with open(home + "/auth.json") as f:
            say({"id": m["id"], "result": {"account": {"type": "chatgpt"}, "workspaceRouting": {"chatgptAccountId": json.load(f).get("account")}}})
    elif method == "config/read":
        say({"id": m["id"], "result": {"config": {}}})
    elif method == "model/list":
        say({"id": m["id"], "result": {"data": [{"model": "m0", "isDefault": True}]}})
    elif method == "thread/start":
        os.makedirs(os.path.dirname(path), exist_ok=True)
        keep("session_meta", {"id": sid, "timestamp": "2026-12-23T10:00:00.000Z", "cwd": os.getcwd(), "source": "vscode"})
        say({"id": m["id"], "result": {"thread": {"id": sid}, "model": "m0"}})
    elif method == "thread/resume":
        found = glob.glob(home + "/sessions/*/*/*/*" + p["threadId"] + ".jsonl")
        if found:
            say({"id": m["id"], "result": {"thread": {"id": sid}, "model": "resumed"}})
        else:
            say({"id": m["id"], "error": {"code": -32600, "message": "no rollout found for thread id " + p["threadId"]}})
    elif method == "turn/start":
        turns += 1
        text = p["input"][0]["text"]
        keep("event_msg", {"type": "user_message", "message": text})
        keep("response_item", {"type": "message", "role": "user", "content": [{"type": "input_text", "text": text}]})
        say({"id": m["id"], "result": {"turn": {"id": "t%d" % turns}}})
        say({"method": "turn/started", "params": {"threadId": sid, "turn": {"id": "t%d" % turns}}})
        if text == "ask":
            say({"id": 5, "method": "item/commandExecution/requestApproval", "params": {"threadId": sid, "turnId": "t1", "itemId": "c1", "command": "ls", "cwd": os.getcwd()}})
            continue
        if text == "limit":
            end("failed", {"message": "You've hit your usage limit.", "codexErrorInfo": "usageLimitExceeded"})
            continue
        keep("event_msg", {"type": "token_count", "info": {"total_token_usage": {"total_tokens": 12 * turns}, "last_token_usage": {"input_tokens": 10, "output_tokens": 2}}})
        say({"method": "item/completed", "params": {"threadId": sid, "item": {"type": "agentMessage", "id": "a", "text": "answer to " + text}}})
        end("completed")
    elif "id" in m and method is None and "result" in m and m["id"] == 5:
        say({"method": "item/completed", "params": {"threadId": sid, "item": {"type": "agentMessage", "id": "a", "text": "told " + json.dumps(m["result"])}}})
        end("completed")
