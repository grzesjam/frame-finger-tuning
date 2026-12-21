#!/usr/bin/env python3
"""Copy the ARM64 headset archive out of a release FrameFingerTuning.exe.

Lets a Linux PC build reuse the published headset package without an ARM64
build machine. Usage: extract-headset-package.py FrameFingerTuning.exe [out.tar.gz]
"""
import hashlib, io, sys, tarfile, zlib


def candidates(blob):
    at = blob.find(b"\x1f\x8b\x08")
    while at >= 0:
        d = zlib.decompressobj(wbits=31)
        try:
            data = d.decompress(blob[at:])
        except zlib.error:
            data = None
        if data is not None and d.eof:
            size = len(blob) - at - len(d.unused_data)
            yield blob[at : at + size], data
        at = blob.find(b"\x1f\x8b\x08", at + 1)


def main():
    if len(sys.argv) not in (2, 3):
        sys.exit(__doc__.strip().splitlines()[-1])
    out = sys.argv[2] if len(sys.argv) == 3 else "FrameFingerTuning-ARM64.tar.gz"
    blob = open(sys.argv[1], "rb").read()
    for packed, data in candidates(blob):
        try:
            names = set(tarfile.open(fileobj=io.BytesIO(data)).getnames())
        except tarfile.TarError:
            continue
        if not {"payload.json", "quick.sh"} <= {n.removeprefix("./") for n in names}:
            continue
        sha = hashlib.sha256(packed).hexdigest()
        # The launcher embeds the archive hash it was built with.
        if sha.encode() not in blob:
            sys.exit(f"Found an archive, but its SHA256 {sha} is not recorded in the EXE.")
        with open(out, "wb") as f:
            f.write(packed)
        print(f"{out}: {len(packed)} bytes   SHA256 {sha}")
        return
    sys.exit("No headset archive found.")


if __name__ == "__main__":
    main()
