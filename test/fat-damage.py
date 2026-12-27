"""Damages the ESP of a raw disk image as a power cut can (F93, for test/esp-boot.sh).

Usage: fat-damage.py <disk image> state    prints "dirty" or "clean": the mark the kernel sets
                                           while the partition is mounted for writing
       fat-damage.py <disk image> shared   gives /Alpine/linux-lts.efi the content of
                                           /Alpine/linux-lts.efi.bak, as if a rename had been cut
                                           short: two names, one chain. fsck.vfat then cuts the
                                           one that comes second in the directory to 0 bytes.
"""
import struct
import sys


class Fat32:
    def __init__(self, f):
        self.f = f
        f.seek(512)
        gpt = f.read(92)
        if gpt[:8] != b"EFI PART":
            sys.exit("fat-damage: no GPT")
        f.seek(struct.unpack_from("<Q", gpt, 72)[0] * 512)
        self.base = struct.unpack_from("<Q", f.read(128), 32)[0] * 512
        b = self.read(0, 512)
        if b[82:87] != b"FAT32":
            sys.exit("fat-damage: the first partition is not FAT32")
        self.sector, spc, reserved, tables = struct.unpack_from("<HBHB", b, 11)
        size = struct.unpack_from("<I", b, 36)[0]
        self.root = struct.unpack_from("<I", b, 44)[0]
        self.table = reserved * self.sector
        self.cluster = spc * self.sector
        self.data = (reserved + tables * size) * self.sector

    def read(self, at, n):
        self.f.seek(self.base + at)
        return self.f.read(n)

    def write(self, at, data):
        self.f.seek(self.base + at)
        self.f.write(data)

    def entries(self, first):
        """(position, long name or short name, first cluster) of each entry of a directory."""
        name = ""
        while 2 <= first < 0xFFFFFF8:
            at = self.data + (first - 2) * self.cluster
            for pos in range(at, at + self.cluster, 32):
                e = self.read(pos, 32)
                if e[0] == 0:
                    return
                if e[0] == 0xE5:
                    name = ""
                elif e[11] == 15:
                    part = (e[1:11] + e[14:26] + e[28:32]).decode("utf-16-le")
                    name = part.split("\0")[0] + name
                else:
                    start = struct.unpack_from("<H", e, 20)[0] << 16 | struct.unpack_from("<H", e, 26)[0]
                    yield pos, (name or e[:11].decode("ascii", "replace").strip()).lower(), start
                    name = ""
            first = struct.unpack("<I", self.read(self.table + first * 4, 4))[0] & 0xFFFFFFF


def main():
    if len(sys.argv) != 3 or sys.argv[2] not in ("state", "shared"):
        sys.exit(__doc__)
    with open(sys.argv[1], "r+b") as f:
        fat = Fat32(f)
        if sys.argv[2] == "state":
            print("dirty" if fat.read(65, 1)[0] & 1 else "clean")
            return
        top = {name: start for _, name, start in fat.entries(fat.root)}
        files = [e for e in fat.entries(top["alpine"]) if e[1].startswith("linux-lts.efi")]
        if [name for _, name, _ in files] != ["linux-lts.efi.bak", "linux-lts.efi"]:
            sys.exit(f"fat-damage: not the two files in the order the test needs: {files}")
        start = files[0][2]
        fat.write(files[1][0] + 20, struct.pack("<H", start >> 16))
        fat.write(files[1][0] + 26, struct.pack("<H", start & 0xFFFF))
        print("shared")


main()
