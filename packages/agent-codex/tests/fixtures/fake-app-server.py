#!/usr/bin/python3
# A stand-in for `codex app-server` for the bridge's test (src/lib.rs): answers the handshake (a resume that fails, a
# new thread, or a fork), echoes turn/start and turn/interrupt, asks on the first turn for one approval and one thing the
# app has no card for, reports the answers.
import json, sys

seen, answers, turns, tools = [], [], 0, None
def say(m):
    print(json.dumps(m), flush=True)

for line in sys.stdin:
    m = json.loads(line)
    if "method" not in m:
        answers.append(m)
        if len(answers) == (3 if tools else 2):
            say({"method": "got", "params": sorted(answers, key=lambda a: a["id"])})
        continue
    seen.append(m["method"])
    if m["method"] == "initialize":
        say({"id": m["id"], "result": {"userAgent": "fake"}})
    elif m["method"] == "skills/list":
        say({"id": m["id"], "result": {"data": []}})
    elif m["method"] == "thread/resume":
        say({"id": m["id"], "error": {"code": -32600, "message": "no rollout found for thread id " + m["params"]["threadId"]}})
    elif m["method"] == "thread/start":
        tools = m["params"].get("dynamicTools")
        say({"id": m["id"], "result": {"thread": {"id": "019a0000-ffff-7000-8000-00000000000f"}, "model": m["params"].get("model")}})
    elif m["method"] == "config/read":
        say({"id": m["id"], "result": {"config": {"mcp_servers": {"mine": {}}}}})
    elif m["method"] == "thread/fork" and m["params"].get("ephemeral"):
        fork = m["params"]
        say({"method": "thread/started", "params": {"thread": {"id": "side", "ephemeral": True}}})
        say({"id": m["id"], "result": {"thread": {"id": "side"}}})
    elif m["method"] == "turn/start" and m["params"]["threadId"] == "side":
        say({"id": m["id"], "result": {}})
        say({"method": "turn/started", "params": {"threadId": "side", "turn": {"id": "s1"}}})
        said = json.dumps({"fork": fork, "text": m["params"]["input"][0]["text"]})
        say({"method": "item/completed", "params": {"threadId": "side", "item": {"type": "agentMessage", "text": said}}})
        say({"method": "turn/completed", "params": {"threadId": "side", "turn": {"id": "s1", "status": "completed"}}})
    elif m["method"] == "thread/fork":
        say({"id": m["id"], "result": {"thread": {"id": "019a0000-ffff-7000-8000-0000000000f2"}, "model": "m0", "forked": m["params"]}})
    elif m["method"] == "model/list":
        say({"id": m["id"], "result": {"data": [{"model": "m9"}, {"model": "m0", "isDefault": True}]}})
    elif m["method"] == "turn/steer":
        say({"method": "echo", "params": m["params"]})
        say({"id": m["id"], "error": {"code": -32600, "message": "no active turn"}})
    elif m["method"] == "turn/interrupt":
        say({"method": "echo", "params": m["params"], "sent": m["id"]})
    elif m["method"] == "turn/start":
        turns += 1
        say({"method": "echo", "params": m["params"], "seen": seen})
        say({"method": "turn/started", "params": {"turn": {"id": "t%d" % turns}}})
        if m["params"]["input"][0]["text"] == "delegate":
            say({"method": "item/started", "params": {"threadId": m["params"]["threadId"], "item": {"type": "subAgentActivity", "id": "a1", "kind": "started", "agentThreadId": "019a0000-ffff-7000-8000-00000000005b", "agentPath": "/root/look"}}})
            say({"method": "turn/started", "params": {"threadId": "019a0000-ffff-7000-8000-00000000005b", "turn": {"id": "u1"}}})
        if turns > 1:
            continue
        say({"id": 5, "method": "item/commandExecution/requestApproval", "params": {"threadId": m["params"]["threadId"], "turnId": "t1", "itemId": "c1", "command": "ls", "cwd": "/v"}})
        say({"id": 6, "method": "item/tool/call", "params": {"namespace": "relay-orch", "tool": "dispatch", "callId": "c5", "arguments": {}}})
        if tools:
            say({"id": 7, "method": "item/tool/call", "params": {"threadId": m["params"]["threadId"], "namespace": "relay-mail", "tool": "search", "callId": "c6", "arguments": {"query": json.dumps(tools)}}})
