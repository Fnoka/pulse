"""Reconstruit la clé de signature Tauri (format minisign) à partir d'une graine courte.

La graine (32 octets, encodée en base64 : 44 caractères) est le seul secret à stocker,
par exemple dans le secret GitHub TAURI_KEY. Tout le reste en est dérivé :
  python scripts/signing_key.py private <graine>   -> valeur de TAURI_SIGNING_PRIVATE_KEY (mot de passe : vide)
  python scripts/signing_key.py public  <graine>   -> clé publique pour tauri.conf.json
  python scripts/signing_key.py new                -> génère une nouvelle graine
"""
import base64
import hashlib
import os
import struct
import sys

from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey
from cryptography.hazmat.primitives.serialization import Encoding, PublicFormat


def derive(seed_b64: str):
    seed = base64.b64decode(seed_b64.strip())
    if len(seed) != 32:
        raise SystemExit("La graine doit faire 32 octets (44 caractères en base64).")
    pk = Ed25519PrivateKey.from_private_bytes(seed).public_key().public_bytes(Encoding.Raw, PublicFormat.Raw)
    key_id = hashlib.blake2b(b"pulse-key-id" + seed, digest_size=8).digest()
    return seed, pk, key_id


def private_key(seed_b64: str) -> str:
    """Clé secrète minisign chiffrée (scrypt) avec un mot de passe vide."""
    seed, pk, key_id = derive(seed_b64)
    sk = seed + pk  # clé secrète Ed25519 de 64 octets
    sig_alg = b"Ed"
    chk = hashlib.blake2b(sig_alg + key_id + sk, digest_size=32).digest()
    salt = hashlib.blake2b(b"pulse-kdf-salt" + seed, digest_size=32).digest()
    opslimit, memlimit = 1_048_576, 33_554_432  # valeurs par défaut de minisign -> N=2^15, r=8, p=1
    stream = hashlib.scrypt(b"", salt=salt, n=1 << 15, r=8, p=1, maxmem=64 * 1024 * 1024, dklen=104)
    secret = bytes(a ^ b for a, b in zip(key_id + sk + chk, stream))
    raw = sig_alg + b"Sc" + b"B2" + salt + struct.pack("<Q", opslimit) + struct.pack("<Q", memlimit) + secret
    text = "untrusted comment: rsign encrypted secret key\n" + base64.b64encode(raw).decode() + "\n"
    return base64.b64encode(text.encode()).decode()


def public_key(seed_b64: str) -> str:
    _, pk, key_id = derive(seed_b64)
    text = (
        f"untrusted comment: minisign public key: {key_id[::-1].hex().upper()}\n"
        + base64.b64encode(b"Ed" + key_id + pk).decode()
        + "\n"
    )
    return base64.b64encode(text.encode()).decode()


if __name__ == "__main__":
    cmd = sys.argv[1] if len(sys.argv) > 1 else ""
    if cmd == "new":
        print(base64.b64encode(os.urandom(32)).decode())
    elif cmd in ("private", "public") and len(sys.argv) > 2:
        print(private_key(sys.argv[2]) if cmd == "private" else public_key(sys.argv[2]))
    else:
        print(__doc__)
        sys.exit(1)
