"""Run a complete session through the shared C interface with a virtual clock."""
import base64
import ctypes as c
import json
import sys

lib = c.CDLL(sys.argv[1])
assert lib.fixreagent_abi() == 1
lib.fixreagent_free.argtypes = [c.c_void_p]
lib.fixreagent_free.restype = None
lib.fixreagent_run.argtypes = [c.c_char_p, c.c_size_t]
lib.fixreagent_run.restype = c.c_void_p
lib.fixreagent_validate.argtypes = [c.c_uint32, c.c_char_p, c.c_size_t]
lib.fixreagent_validate.restype = c.c_void_p


def read(pointer):
    assert pointer
    try:
        return json.loads(c.string_at(pointer))
    finally:
        lib.fixreagent_free(pointer)


def run(op, **args):
    data = json.dumps(dict(version="FIX.4.4", op=op, **args)).encode()
    answer = read(lib.fixreagent_run(data, len(data)))
    assert "ok" in answer, answer
    return answer["ok"]


def peer(body):
    body = body.replace("|", "\x01").encode()
    raw = b"8=FIX.4.4\x019=%d\x01" % len(body) + body
    raw += b"10=%03d\x01" % (sum(raw) % 256)
    assert read(lib.fixreagent_validate(44, raw, len(raw)))["ok"]["outcome"] == "Pass"
    return dict(flow="Received", capture="Complete", bytes=base64.b64encode(raw).decode())


def append(message):
    step = len(log["events"]) + 1
    log["header"]["end_ms"] = step
    log["events"].append(dict(id=step, elapsed_ms=step, session="demo", connection=1,
                              kind={"Message": message}))


assert "error" in read(lib.fixreagent_run(None, 1))
assert "error" in read(lib.fixreagent_run(b"{", 1))
lib.fixreagent_free(None)
assert len(run("catalogue")["scenarios"]) >= 16
options = dict(local="A", peer="B", utc_ms=1797156000000, seed=47)
args = dict(scenario="test_request", options=options)
initial = run("plan", **args)
log = initial["recording"]
for response in ["35=A|49=B|56=A|34=1|52=20261213-10:00:00|98=0|108=30|",
                 "35=0|49=B|56=A|34=2|52=20261213-10:00:00|112=" + initial["plan"]["test_req_id"] + "|"]:
    action = run("plan", recording=log, **args)["next"]
    assert action["action"] == "send"
    append(dict(action["message"], flow="Sent"))
    assert run("plan", recording=log, **args)["next"]["action"] == "wait"
    append(peer(response))
assert run("plan", recording=log, **args)["next"] == {"action": "done", "outcome": "Pass"}
assert run("coverage", recording=log)["coverage"]["cases"]["test_request"]["outcome"] == "Pass"
replies = [[e["kind"]["Message"]] for e in log["events"][1::2]]
assert run("simulate", **args, seed=1, max_delay_ms=100, replies=replies)["outcome"] == "Pass"
assert run("differences", left=log, right=log) == []
assert run("replay", recording=log)["checks"]
message = initial["next"]["message"]
assert run("compare", left=message, right=message) == []
bad = run("mutate", message=message, edit={"kind": "bad_checksum"})
assert run("validate", message=bad)["findings"][0]["rule"] == "frame.checksum"
assert run("covering_rows", rows=[[1, 2], [1, 2]], strength=2, seed=0) == [0]
log["events"].pop()
log["header"]["end_ms"] = 3000
assert len(run("reduce", recording=log, scenario="test_request")["events"]) == 1
print("C static and shared output match. Shared session and replay passed.")
