"""Reference signer for Orchestrator's /api/v1 (docs/api-design.md §1.3-1.5).

No SDK and no CLI: a few functions a client can copy. Needs the `cryptography` package.

    python -I tests/ref_signer.py check [docs/api-vectors.json]   # rebuild and verify the v1 vectors

Anything else prints this and exits 2.

Use from your own code:

    key = new_key()
    bundle = make_bundle(key, None, install_id, challenge, "my-script")   # paste in the window
    headers = sign_request(key, install_id, client_id, "GET", "/api/v1/workspaces", b"")
"""
import base64
import hashlib
import json
import os
import secrets
import struct
import sys
import time

from cryptography.hazmat.primitives import hashes, serialization
from cryptography.hazmat.primitives.asymmetric import ec


def lp(b):
    if isinstance(b, str):
        b = b.encode("utf-8")
    return struct.pack(">I", len(b)) + b


def req_string(install_id, client, method, target, body, ts, nonce):
    body_hash = hashlib.sha256(body).hexdigest()
    return b"orch/v1 req\0" + lp(install_id) + lp(client) + lp(method) + lp(target) + lp(body_hash) + lp(str(ts)) + lp(nonce)


def enroll_pop_string(install_id, challenge, dev, read_key, sign_key):
    return b"orch/v1 enroll-pop\0" + lp(install_id) + lp(challenge) + lp(dev) + lp(read_key) + lp(sign_key or "")


def new_key():
    return ec.generate_private_key(ec.SECP256R1())


def public_b64(key):
    raw = key.public_key().public_bytes(serialization.Encoding.X962, serialization.PublicFormat.UncompressedPoint)
    return base64.b64encode(raw).decode()


def sign(key, msg):
    return base64.b64encode(key.sign(msg, ec.ECDSA(hashes.SHA256()))).decode()


def fingerprint(key_b64):
    d = hashlib.sha256(base64.b64decode(key_b64)).digest()
    bits = int.from_bytes(d[:8], "big")
    alphabet = "0123456789ABCDEFGHJKMNPQRSTVWXYZ"
    chars = "".join(alphabet[(bits >> (64 - 5 * (i + 1))) & 31] for i in range(10))
    return chars[:5] + "-" + chars[5:]


def make_bundle(read_key, sign_key, install_id, challenge, dev):
    rk = public_b64(read_key)
    sk = public_b64(sign_key) if sign_key else None
    msg = enroll_pop_string(install_id, challenge, dev, rk, sk)
    b = {"v": 1, "dev": dev, "read_key": rk, "pop_r": sign(read_key, msg)}
    if sign_key:
        b["sign_key"] = sk
        b["pop_s"] = sign(sign_key, msg)
    return json.dumps(b)


def sign_request(key, install_id, client, method, target, body=b"", ts=None, nonce=None):
    ts = int(time.time()) if ts is None else ts
    nonce = nonce or secrets.token_urlsafe(18)
    sig = sign(key, req_string(install_id, client, method, target, body, ts, nonce))
    return {"Authorization": f"Orch-Sig v=1,client={client},ts={ts},nonce={nonce},sig={sig}"}


def sha(x):
    if isinstance(x, str):
        x = x.encode("utf-8")
    return hashlib.sha256(x).hexdigest()


def intent_parts(kind, f):
    """The fields of each intent kind after lp(ws) (docs/api-design.md section 1.6), built
    from what the phone showed. Texts are raw; the string carries their SHA-256."""
    b = lambda v: "1" if v else "0"
    if kind == "decide":
        return [f["item_id"], f["decision"], f.get("revision", ""), f["payload_hash"], sha(f.get("reason", ""))]
    if kind == "batch":
        out = [str(len(f["items"]))]
        for i in f["items"]:
            out += [i["item_id"], i["decision"], i["payload_hash"], sha(i.get("reason", ""))]
        return out
    if kind == "control":
        return [f["action"], f["target"]]
    if kind == "revise":
        return [f["item_id"], f["base_hash"], sha(f["payload"])]
    if kind == "done":
        return [f["item_id"], f["files_hash"]]
    if kind == "inbox":
        return [f["name"], sha(f["data"] if isinstance(f.get("data"), bytes) else f["data_utf8"])]
    if kind == "need":
        text = f["title"] + "\n" + f["tldr"] + "\n" + f["why"]
        a = f["action"]
        # As the server reads them: a number that isn't a whole u64 (absent, null, 1.5,
        # "3") counts as "", and so does a text that isn't a string.
        num = lambda v: str(v) if isinstance(v, int) and not isinstance(v, bool) and 0 <= v < 2**64 else ""
        txt = lambda v: v if isinstance(v, str) else ""
        until, step, note = num(f.get("until")), num(f.get("step")), txt(f.get("text"))
        params = {"snooze": until, "step": step, "stuck": step + "\n" + note, "done": note,
                  "dismiss": note, "answer": txt(f.get("answers_raw"))}.get(a, "")
        return [f["entry_id"], f["entry_kind"], sha(text), a, sha(params)]
    if kind == "resolve":
        return [f["thread"], b(f["resolved"]), sha(f.get("note", ""))]
    if kind == "chat":
        return [f["thread"], f["turn_id"], sha(f["text"]), sha("\n".join(f.get("attachment_sha256", []))), b(f.get("queue", False))]
    if kind == "revoke":
        return []
    # 0.7.2b
    if kind == "permission":
        # The input preview exactly as shown; the body sends sha(input) as input_hash.
        return [f["prompt_id"], f["thread"], f["tool"], sha(f["input"]), f["choice"], sha(f.get("reason", ""))]
    if kind == "kill_all":
        # No ws field. The body sends this hash as resumes_hash.
        return [resumes_hash(f["resuming"])]
    if kind == "chat_op":
        op = f["op"]
        if op == "edit":  # the body sends thread_epoch as subject
            thread, ref, subject, text = f["thread"], f["mid"], f["thread_epoch"], f["text"]
        elif op == "answer":  # the body sends question_hash as subject
            thread, ref, subject, text = "", f["question_id"], question_hash(f["questions"]), f["answers_raw"]
        elif op == "need_answer":  # the body sends the entry text hash as subject
            thread, ref, subject, text = "", f["entry_id"], sha(f["title"] + "\n" + f["tldr"] + "\n" + f["why"]), f["answers_raw"]
        elif op == "thread_create":
            thread, ref, subject, text = "", "\n".join([f["name"], f.get("backend", ""), f.get("model", ""), f.get("effort", "")]), "", f.get("task", "")
        elif op == "handoff":
            thread, ref, subject, text = f["thread"], "", "", ""
        else:
            raise ValueError(op)
        return [op, thread, ref, subject, sha(text)]
    raise ValueError(kind)


def resumes_hash(ids):
    """kill_all: the workspace ids that would resume, sorted, joined by \\n, hashed."""
    return sha("\n".join(sorted(ids)))


def question_hash(questions):
    """chat_op answer's subject, from the typed fields the phone decoded and shows (never
    the response's raw bytes). Absent (or null) header and description are "",
    multi_select is "1"/"0", or "" when the question has none."""
    def text(v, required=False):
        if isinstance(v, str):
            return v
        if v is None and not required:
            return ""
        raise ValueError("a field the phone can't show as text: answer it on the PC")
    # The same shape rules as the server's typed_questions: anything else isn't signable.
    if not isinstance(questions, list):
        raise ValueError("questions isn't a list")
    out = lp(str(len(questions)))
    for q in questions:
        if not isinstance(q, dict):
            raise ValueError("a question isn't an object")
        ms = q.get("multi_select")
        if ms is not None and not isinstance(ms, bool):
            raise ValueError("multi_select isn't a boolean")
        opts = q.get("options")
        if opts is None:
            opts = []
        elif not isinstance(opts, list):
            raise ValueError("options isn't a list")
        out += lp(text(q.get("header"))) + lp(text(q.get("question"), True))
        out += lp("" if ms is None else ("1" if ms else "0")) + lp(str(len(opts)))
        for o in opts:
            if not isinstance(o, dict):
                raise ValueError("an option isn't an object")
            out += lp(text(o.get("label"), True)) + lp(text(o.get("description")))
    return sha(out)


def intent_string(kind, install_id, client, ws, f, ts, nonce):
    # Labels spell "_" as "-": kill_all is "orch/v1 kill-all\0", chat_op "orch/v1 chat-op\0".
    out = ("orch/v1 " + kind.replace("_", "-") + "\0").encode() + lp(install_id) + lp(client)
    if ws is not None:
        out += lp(ws)
    for x in intent_parts(kind, f):
        out += lp(x)
    return out + lp(str(ts)) + lp(nonce)


def sign_intent(key, kind, install_id, client, ws, f, ts=None, nonce=None):
    """The Orch-Intent header for one intent (its own nonce and ts, used once)."""
    ts = int(time.time()) if ts is None else ts
    nonce = nonce or secrets.token_urlsafe(18)
    sig = sign(key, intent_string(kind, install_id, client, ws, f, ts, nonce))
    return {"Orch-Intent": f"v=1,kind={kind},client={client},ts={ts},nonce={nonce},sig={sig}"}


def check(path):
    v = json.load(open(path, encoding="utf-8"))
    pub = base64.b64decode(v["test_key"]["public_x963_b64"])
    vk = ec.EllipticCurvePublicKey.from_encoded_point(ec.SECP256R1(), pub)
    for x in v["v1"]:
        f = x["fields"]
        if x["kind"] == "req":
            s = req_string(f["install_id"], f["client"], f["method"], f["target"], f["body"].encode(), f["ts"], f["nonce"])
        else:
            s = enroll_pop_string(f["install_id"], f["challenge"], f["dev"], f["read_key"], f["sign_key"])
        assert s.hex() == x["string_hex"], x["kind"]
        vk.verify(base64.b64decode(x["sig"]), s, ec.ECDSA(hashes.SHA256()))
    for x in v["intents"]:
        f = x["fields"]
        s = intent_string(x["kind"], f["install_id"], f["client"], f.get("ws"), f, f["ts"], f["nonce"])
        assert s.hex() == x["string_hex"], x["kind"]
        vk.verify(base64.b64decode(x["sig"]), s, ec.ECDSA(hashes.SHA256()))
    assert fingerprint(base64.b64encode(bytes([4] + list(range(1, 65)))).decode()) == "1V9TD-AWNFZ"
    # Params the server reads as "" (a null or non-integer until/step, a non-string text).
    entry = {"entry_id": "n", "entry_kind": "action", "title": "t", "tldr": "", "why": ""}
    for a, odd in [("snooze", {"until": None}), ("snooze", {"until": "1h"}), ("step", {"step": 1.5}), ("stuck", {"step": None, "text": None}), ("done", {"text": 5})]:
        want = {"stuck": "\n"}.get(a, "")
        assert intent_parts("need", dict(entry, action=a, **odd))[4] == sha(want), (a, odd)
    for q in v["question_hash"]:
        assert question_hash(q["questions"]) == q["question_hash"], q
    # Shapes the server's typed_questions refuses (window_only): never signed here either.
    for bad in [[{"question": "Q", "options": {}}], [{"question": "Q", "options": ""}], [{"question": "Q", "options": 0}],
                [{"question": "Q", "options": ["a"]}], ["Q"], {"question": "Q"}, [{"question": "Q", "options": [{"label": 1}]}]]:
        try:
            question_hash(bad)
        except ValueError:
            continue
        raise AssertionError(f"question_hash took an unsignable question: {bad}")
    assert question_hash([{"question": "Q", "options": None}]) == question_hash([{"question": "Q"}])
    for r in v["resumes_hash"]:
        assert resumes_hash(r["resuming"]) == r["resumes_hash"] == sha(r["sorted_joined"]), r
    for k in ["permission", "kill_all", "chat_op"]:
        assert any(x["kind"] == k for x in v["intents"]), k
    ops = {x["fields"]["op"] for x in v["intents"] if x["kind"] == "chat_op"}
    assert ops == {"edit", "answer", "need_answer", "thread_create", "handoff"}, ops
    print(f"ok: {len(v['v1'])} v1 and {len(v['intents'])} intent vectors, {len(v['question_hash'])} question_hash and {len(v['resumes_hash'])} resumes_hash vectors rebuild and verify")


VECTORS = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "docs", "api-vectors.json")

if __name__ == "__main__":
    if len(sys.argv) in (2, 3) and sys.argv[1] == "check":
        check(sys.argv[2] if len(sys.argv) == 3 else VECTORS)
    else:
        print(__doc__, file=sys.stderr)
        sys.exit(2)
