import json
import random
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[3]
sys.path.insert(0, str(ROOT / "tools/measure"))
import dup_blobs

TOOL = ROOT / "tools/measure/dup_blobs.py"


def noise(n: int, seed: int) -> bytes:
    return random.Random(seed).randbytes(n)


def run(*args: str) -> subprocess.CompletedProcess:
    return subprocess.run([sys.executable, "-B", str(TOOL), *args], capture_output=True, text=True)


def scan(data: bytes, min_bytes: int = 4096):
    blobs, fills, _ = dup_blobs.scan_binary(data, min_bytes)
    return blobs, fills, dup_blobs.wasted_bytes(blobs)


class BinaryScan(unittest.TestCase):
    def test_two_copies_at_unaligned_offsets(self):
        blob = noise(5000, 1)
        data = noise(1237, 2) + b"\x01" + blob + b"\x03" + noise(3001, 3) + b"\x02" + blob + b"\x04" + noise(777, 4)
        first = 1238
        second = first + 5000 + 1 + 3001 + 1
        blobs, fills, wasted = scan(data)
        self.assertEqual([(b.length, b.offsets) for b in blobs], [(5000, (first, second))])
        self.assertEqual((blobs[0].wasted, wasted, fills), (5000, 5000, []))

    def test_every_offset_pair_is_found(self):
        rng = random.Random(5)
        base = noise(60000, 6)
        for _ in range(40):
            length = rng.choice([4096, 4100, 7777])
            src = rng.randrange(0, len(base) - length)
            dst = rng.choice([rng.randrange(0, src + 1), rng.randrange(src + length, len(base) + 1)])
            data = base[:dst] + base[src : src + length] + base[dst:]
            blobs, _, wasted = scan(data)
            self.assertGreaterEqual(wasted, length, (src, dst, length))
            self.assertTrue(any(dst in b.offsets and b.length >= length for b in blobs), (src, dst, length))

    def test_zero_runs_inside_a_copy_do_not_hide_it(self):
        blob = bytearray(noise(4096, 70))
        for at in (0, 1953, 3906):
            blob[at : at + 32] = bytes(32)
        for first, second in ((3906, 3906 * 3), (3906 * 2, 3906 * 5), (0, 3906 * 4)):
            data = bytearray(noise(3906 * 6, 71))
            data[first : first + 4096] = blob
            data[second : second + 4096] = blob
            blobs, _, wasted = scan(bytes(data))
            self.assertEqual([(b.length, b.offsets) for b in blobs], [(4096, (first, second))])
            self.assertEqual(wasted, 4096)

    def test_sparse_table_is_found_at_any_offset(self):
        rng = random.Random(72)
        base = noise(30000, 73)
        found = 0
        for _ in range(200):
            zero_rows = set(rng.sample(range(64), 32))
            table = b"".join(bytes(64) if row in zero_rows else rng.randbytes(64) for row in range(64))
            first = rng.randrange(0, 12000)
            second = rng.randrange(first, len(base) + 1)
            data = base[:first] + table + base[first:second] + table + base[second:]
            blobs, _, wasted = scan(data)
            found += any(b.length >= 4096 and second + 4096 - first in {o - b.offsets[0] for o in b.offsets} for b in blobs)
        self.assertEqual(found, 200)

    def test_copied_periodic_region_is_one_blob(self):
        for period, repeats in ((100, 80), (500, 30)):
            region = noise(period, 74) * repeats
            size = len(region)
            data = noise(5000, 75) + b"\x01" + region + b"\x02" + noise(5000, 76) + b"\x03" + region + b"\x04" + noise(5000, 77)
            first, second = 5001, 5001 + size + 1 + 5000 + 1
            blobs, fills, wasted = scan(data)
            self.assertEqual([(b.length, b.offsets) for b in blobs], [(size, (first, second))])
            self.assertEqual(wasted, size)
            self.assertEqual([(f.offset, f.length, f.period) for f in fills], [(first, size, period), (second, size, period)])

    def test_adjacent_copies_count_each_copy_once(self):
        blob = noise(4500, 7)
        data = noise(100, 8) + b"\x01" + blob * 3 + b"\x02" + noise(100, 9)
        blobs, _, wasted = scan(data)
        self.assertEqual([(b.length, b.offsets) for b in blobs], [(4500, (101, 4601, 9101))])
        self.assertEqual((blobs[0].wasted, wasted), (9000, 9000))

    def test_overlapping_blobs_waste_each_byte_once(self):
        a, b, c = noise(3000, 10), noise(5000, 11), noise(3000, 12)
        gap = [noise(500, 20 + k) + bytes([k + 1]) for k in range(4)]
        data = gap[0] + a + b + c + gap[1] + a + b + bytes([0xA1]) + gap[2] + bytes([0xB1]) + b + c + gap[3]
        blobs, _, wasted = scan(data)
        lengths = sorted(blob.length for blob in blobs)
        self.assertIn(len(a + b), lengths)
        self.assertIn(len(b + c), lengths)
        self.assertEqual(wasted, len(a + b) + len(b + c))

    def test_copy_below_the_limit_is_not_reported(self):
        short, exact = noise(4095, 13), noise(4096, 14)
        data = b"\x01" + short + b"\x02" + noise(900, 15) + b"\x03" + short + b"\x04" + noise(900, 16)
        self.assertEqual(scan(data)[0], [])
        data = b"\x01" + exact + b"\x02" + noise(900, 15) + b"\x03" + exact + b"\x04" + noise(900, 16)
        self.assertEqual([b.length for b in scan(data)[0]], [4096])
        self.assertEqual([b.length for b in scan(b"\x05" + short + b"\x06" + short + b"\x07", 1024)[0]], [4095])

    def test_fill_runs_are_not_duplicated_blobs(self):
        data = noise(300, 17) + bytes(20000) + noise(300, 18) + b"\xff" * 5000 + noise(300, 19)
        blobs, fills, wasted = scan(data)
        self.assertEqual((blobs, wasted), ([], 0))
        self.assertEqual(fills, [dup_blobs.Fill(300, 20000, 1), dup_blobs.Fill(20600, 5000, 1)])

    def test_fill_runs_with_the_same_edge_bytes_are_not_duplicated_blobs(self):
        data = noise(300, 78) + b"\x00\x01" + bytes(5059) + noise(300, 79) + b"\x00\x01" + bytes(15311) + noise(300, 80)
        blobs, fills, wasted = scan(data)
        self.assertEqual((blobs, wasted), ([], 0))
        self.assertEqual([(f.offset, f.length) for f in fills], [(302, 5059), (5663, 15311)])

    def test_short_period_pattern_is_one_fill(self):
        data = noise(300, 21) + noise(100, 22) * 80 + noise(300, 23)
        blobs, fills, wasted = scan(data)
        self.assertEqual((blobs, wasted), ([], 0))
        self.assertEqual([(f.offset, f.length, f.period) for f in fills], [(300, 8000, 100)])


class Workspace(unittest.TestCase):
    def setUp(self):
        self.dir = tempfile.TemporaryDirectory()
        self.root = Path(self.dir.name)
        self.addCleanup(self.dir.cleanup)

    def write(self, rel: str, body: str | bytes) -> Path:
        path = self.root / rel
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_bytes(body if isinstance(body, bytes) else body.encode())
        return path

    def crate(self, name: str, lib: str) -> None:
        self.write(f"crates/{name}/Cargo.toml", f'[package]\nname = "{name}"\n')
        self.write(f"crates/{name}/src/lib.rs", lib)


class SourceAttribution(Workspace):
    def test_each_blob_names_its_source_file(self):
        font, table = noise(6000, 30), noise(5000, 31)
        self.write("crates/fonts-a/data/serif.otf", font)
        self.crate("tables-b", 'static T: &[u8] = include_bytes!("../res/table.bin");\n')
        self.write("crates/tables-b/res/table.bin", table)
        binary = self.write("weavon", b"\x01" + font + b"\x02" + table + b"\x03" + font + b"\x04" + table + b"\x05")
        result = run("binary", str(binary), "--source-root", str(self.root), "--json")
        self.assertEqual(result.returncode, 0, result.stderr)
        report = json.loads(result.stdout)
        found = {blob["length"]: [s["path"] for s in blob["sources"]] for blob in report["blobs"]}
        self.assertEqual(found, {6000: ["crates/fonts-a/data/serif.otf"], 5000: ["crates/tables-b/res/table.bin"]})
        self.assertEqual(report["wasted"], 11000)
        self.assertEqual([blob["wasted"] for blob in report["blobs"]], [6000, 5000])

    def test_out_dir_include_resolves_through_the_build_dir(self):
        packed = noise(8000, 32)
        self.crate("data-c", 'static B: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/data.zlib"));\n')
        self.write("target/dist/build/data-c-0123abcd/out/data.zlib", packed)
        binary = self.write("weavon", b"\x01" + packed + b"\x02" + packed + b"\x03")
        result = run("binary", str(binary), "--source-root", str(self.root),
                     "--build-dir", str(self.root / "target/dist"), "--json")
        sources = [s["path"] for s in json.loads(result.stdout)["blobs"][0]["sources"]]
        self.assertEqual(len(sources), 1)
        self.assertTrue(sources[0].endswith("build/data-c-0123abcd/out/data.zlib"), sources)


class Assets(Workspace):
    def scan(self, **kwargs):
        return {a.location: a for a in dup_blobs.scan_assets(self.root, 4096, **kwargs)}

    def test_array_sizes_follow_the_element_layout(self):
        words = ", ".join(f'"w{i:04}"' for i in range(300))
        self.crate("tables", (
            "pub static WIDE: [u16; 3000] = [0; 3000];\n"
            "const PAIRS: &[(u32, u8)] = &[" + ", ".join(f"({i}, 1)" for i in range(600)) + "];\n"
            f"const WORDS: &[&str] = &[{words}];\n"
            "const SMALL: [u8; 4095] = [0; 4095];\n"
            'static BYTES: &[u8] = b"not an array literal";\n'
        ))
        found = self.scan()
        self.assertEqual(
            {loc.split(":")[1]: (a.kind, a.name, a.size) for loc, a in found.items()},
            {"1": ("static", "WIDE", 6000), "2": ("const", "PAIRS", 4800), "3": ("const", "WORDS", 300 * 16 + 300 * 5)},
        )

    def test_commas_inside_strings_do_not_count_as_elements(self):
        body = ", ".join('"a, b, c, d, e, f"' for _ in range(400))
        self.crate("strings", f"const S: &[&str] = &[{body}];\n")
        (asset,) = self.scan().values()
        self.assertEqual(asset.size, 400 * 16 + 400 * 16)

    def test_same_bytes_in_two_crates_are_marked(self):
        table = "pub const T: [u32; 2048] = [7; 2048];\n"
        self.crate("one", table)
        self.crate("two", "\n" + table)
        self.write("crates/one/data/blob.bin", noise(5000, 40))
        self.write("crates/two/data/copy.bin", noise(5000, 40))
        self.write("crates/one/src/embed.rs", 'pub static B: &[u8] = include_bytes!("../data/blob.bin");\n')
        self.write("crates/two/src/embed.rs", 'pub static B: &[u8] = include_bytes!("../data/copy.bin");\n')
        found = self.scan()
        self.assertEqual(found["crates/one/src/lib.rs:1"].same_as, ("crates/two/src/lib.rs:2",))
        self.assertEqual(found["crates/two/src/embed.rs:1"].same_as, ("crates/one/src/embed.rs:1",))
        self.assertEqual(found["crates/one/src/embed.rs:1"].resolved, "crates/one/data/blob.bin")

    def test_test_code_is_not_library_code(self):
        self.write("crates/lib/data/big.bin", noise(6000, 41))
        self.crate("lib", (
            "#[cfg(test)]\nmod cases;\n"
            "pub static KEEP: [u8; 5000] = [1; 5000];\n"
            '#[cfg(test)]\nmod tests {\n    static T: &[u8] = include_bytes!("../data/big.bin");\n}\n'
            "pub static AFTER: [u16; 4096] = [2; 4096];\n"
        ))
        self.write("crates/lib/src/cases.rs", "pub static GONE: [u8; 9000] = [0; 9000];\n")
        self.write("crates/lib/tests/it.rs", 'static T: &[u8] = include_bytes!("../data/big.bin");\n')
        self.assertEqual(sorted(a.name for a in self.scan().values()), ["AFTER", "KEEP"])

    def test_out_dir_include_without_build_dir_is_unresolved(self):
        self.crate("gen", 'static B: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/x.zlib"));\n')
        (asset,) = self.scan().values()
        self.assertEqual((asset.name, asset.size), ("$OUT_DIR/x.zlib", None))
        self.write("target/dist/build/gen-1/out/x.zlib", noise(4096, 42))
        (asset,) = self.scan(build_dir=self.root / "target/dist").values()
        self.assertEqual(asset.size, 4096)

    def test_generated_tables_in_out_dir_code_are_listed(self):
        self.crate("gen", 'include!(concat!(env!("OUT_DIR"), "/index.rs"));\n')
        self.write("target/dist/build/gen-1/out/index.rs", "pub static INDEX: [u64; 1024] = [0; 1024];\n")
        (asset,) = self.scan(build_dir=self.root / "target/dist").values()
        self.assertEqual((asset.location, asset.size), ("gen/$OUT_DIR/index.rs:1", 8192))


class CommandLine(Workspace):
    def binary(self) -> Path:
        blob = noise(5000, 50)
        return self.write("weavon", b"\x01" + blob + b"\x02" + noise(64, 51) + b"\x03" + blob + b"\x04")

    def test_fail_above_wasted_is_a_strict_limit(self):
        binary = str(self.binary())
        at_limit = run("binary", binary, "--fail-above-wasted", "5000")
        over = run("binary", binary, "--fail-above-wasted", "4999")
        self.assertEqual((at_limit.returncode, over.returncode), (0, 1))
        self.assertIn(f"{5000:,} B in extra copies, limit {4999:,} B", over.stderr)

    def test_table_output_names_length_copies_and_waste(self):
        result = run("binary", str(self.binary()))
        self.assertEqual(result.returncode, 0)
        self.assertIn(f"1 duplicated blobs of {4096:,} B or more, {5000:,} B in extra copies", result.stdout)
        self.assertRegex(result.stdout, r"5,000\s+2\s+5,000\s+0x1, 0x13cb")

    def test_json_output_has_the_report_fields(self):
        report = json.loads(run("binary", str(self.binary()), "--json").stdout)
        self.assertEqual(report["wasted"], 5000)
        self.assertEqual(report["blobs"], [{"length": 5000, "offsets": [1, 5067], "sources": [], "wasted": 5000}])

    def test_assets_json(self):
        self.crate("t", "pub static T: [u32; 1500] = [0; 1500];\n")
        result = run("assets", str(self.root), "--json")
        self.assertEqual([(a["name"], a["size"]) for a in json.loads(result.stdout)], [("T", 6000)])

    def test_missing_inputs_exit_2(self):
        self.assertEqual(run("binary", str(self.root / "absent")).returncode, 2)
        self.assertEqual(run("binary", str(self.binary()), "--source-root", str(self.root / "absent")).returncode, 2)
        self.assertEqual(run("assets", str(self.root / "absent")).returncode, 2)


if __name__ == "__main__":
    unittest.main()
