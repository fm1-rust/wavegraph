"""Run the packager shipped with WaveGraph's locked fm1-assets dependency."""

import json
from pathlib import Path
import runpy
import struct
import subprocess
import sys
import zlib


def packager():
    manifest = Path(__file__).resolve().parents[1] / "Cargo.toml"
    metadata = json.loads(subprocess.check_output([
        "cargo", "metadata", "--locked", "--format-version=1", "--manifest-path", str(manifest),
    ]))
    manifests = {p["id"]: Path(p["manifest_path"]) for p in metadata["packages"]}
    app = next(n for n in metadata["resolve"]["nodes"] if manifests[n["id"]] == manifest)
    assets = next(dep for dep in app["deps"] if dep["name"] == "fm1_assets")
    return manifests[assets["pkg"]].parent / "tools" / "package.py"


def build(image):
    import fm1app
    from pi32v2isa.oracle import read_exec

    bsp = runpy.run_path(str(packager()))
    bsp["build"](image)
    elf = read_exec(image.read_bytes())
    symbols = {name: (address, size) for name, address, size, *_ in elf["symbols"]}
    start = symbols["__fm1_storage_start"][0]
    sectors = symbols["__fm1_storage_copy_sectors"][0]
    slots = symbols["__fm1_storage_slots"][0]
    copy = sectors * fm1app.SECTOR
    seed, = (section for section in elf["sections"] if section["name"] == ".wavegraph_factory")
    if seed["flags"] & 2:
        raise ValueError("factory seed unexpectedly occupies application flash")
    payload = image.read_bytes()[seed["offset"]:seed["offset"] + seed["size"]]
    length = len(payload)
    raw = image.with_suffix(".bin").read_bytes()
    if start + slots * 2 * copy != 0xdc000:
        raise ValueError("inconsistent BSP linker geometry")
    if slots != 1 or payload[:4] != b"WGS1" or length > copy - 512:
        raise ValueError("factory bank does not fit the BSP reservation")
    # The BSP packager puts its sector-aligned flash.bin last in the FWSC.
    # Preserve its entire encrypted app directory and both CRC-covered files.
    end = fm1app.BOOT_AREA + fm1app.APP_AT + len(raw)
    installed = end + (-end % fm1app.SECTOR)
    package = image.with_suffix(".fwsc")
    original = package.read_bytes()
    if installed > start or len(original) != 0x400 + 20 + installed:
        raise ValueError("unexpected application package layout")
    flash = bytearray(original[-installed:])
    flash.extend(b"\xff" * (start + 2 * copy - installed))
    # Seed the first atomic copy. Reinstalling must erase the second copy too:
    # a newer generation there would otherwise win on the next boot.
    tag = b"F1S2WGSE" + bytes((0, slots, sectors, 0))
    header = struct.pack("<4sII", b"DONE", 0, length)
    checksum = zlib.crc32(header, zlib.crc32(tag, zlib.crc32(payload)))
    flash[start:start + len(tag)] = tag
    flash[start + 256:start + 256 + length] = payload
    commit = start + copy - 256
    flash[commit:commit + 16] = header + struct.pack("<I", checksum)
    package.write_bytes(fm1app.package(flash, "FM-1_901"))
    # The raw emulator boots at the entry, bypassing the installer's flash image.
    # Give its plain XIP window the same complete reservation at the same offsets.
    raw_start = fm1app.BOOT_AREA + fm1app.APP_AT
    image.with_suffix(".bin").write_bytes(raw + b"\xff" * (start - raw_start - len(raw)) + flash[start:])
    print(f"SEQ bank {length:,} bytes, {copy - 512:,} usable per copy, "
          f"factory reset range {start:#x}..{len(flash):#x}, "
          f"{start - installed:,} bytes between assets and bank")


if __name__ == "__main__":
    build(Path(sys.argv[1]))
