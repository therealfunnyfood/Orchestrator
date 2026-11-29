"""Reference signer for Orchestrator's /api/v1 (docs/api-design.md §1.3-1.5).

No SDK and no CLI: a few functions a client can copy. Needs the `cryptography` package.

    python -I tests/ref_signer.py check docs/api-vectors.json   # rebuild and verify the v1 vectors

Use from your own code:

    key = new_key()
    bundle = make_bundle(key, None, install_id, challenge, "my-script")   # paste in the window
    headers = sign_request(key, install_id, client_id, "GET", "/api/v1/workspaces", b"")
"""
import base64
import hashlib
import json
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
    assert fingerprint(base64.b64encode(bytes([4] + list(range(1, 65)))).decode()) == "1V9TD-AWNFZ"
    print(f"ok: {len(v['v1'])} v1 vectors rebuild and verify")


if __name__ == "__main__":
    if len(sys.argv) == 3 and sys.argv[1] == "check":
        check(sys.argv[2])
    else:
        print(__doc__)
