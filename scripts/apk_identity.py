"""APK v2 package identity independent of the signature member.

The signed control and data bytes (including compression) must never change
under a published name-version. No external key or network access.
"""
import hashlib
import io
import tarfile
import zlib

LIMIT = 1024 * 1024


def body_digest(path):
    with path.open("rb") as src:
        decoder = zlib.decompressobj(31)
        plain = bytearray()
        while not decoder.eof:
            chunk = src.read(65536)
            if not chunk:
                raise ValueError(f"truncated APK signature: {path.name}")
            plain.extend(decoder.decompress(chunk, LIMIT - len(plain) + 1))
            if len(plain) > LIMIT or decoder.unconsumed_tail:
                raise ValueError(f"oversized APK signature: {path.name}")
            if decoder.unused_data:
                src.seek(-len(decoder.unused_data), 1)
        with tarfile.open(fileobj=io.BytesIO(plain), mode="r:") as tar:
            entries = tar.getmembers()
            if not entries or any(not e.isfile() or not e.name.removeprefix("./").startswith(".SIGN.") for e in entries):
                raise ValueError(f"missing APK v2 signature member: {path.name}")
        if src.read(3) != b"\x1f\x8b\x08":
            raise ValueError(f"missing APK v2 control stream: {path.name}")
        src.seek(-3, 1)
        return hashlib.file_digest(src, "sha256").hexdigest()
