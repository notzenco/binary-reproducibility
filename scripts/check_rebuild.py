"""Check the controlled demo and write the successful verification to stdout."""
import argparse
from hashlib import sha256
from itertools import zip_longest
import json
from pathlib import Path
from struct import unpack_from
import subprocess
from tempfile import TemporaryDirectory


def check_layout(pair, left, right):
    """Recount every position in the fixture, including omitted ranges."""
    view = pair["attribution"]
    sections = {s["name"]: s for s in pair["sections"]}
    different = {i for i, (a, b) in enumerate(zip_longest(left, right)) if a != b}
    remaining = different.copy()
    for row in view["sections"]:
        section = sections[row["name"]]
        a, b = section["left"], section["right"]
        x, y = left[a["start"]:a["end"]], right[b["start"]:b["end"]]
        shift = b["start"] - a["start"]
        if shift != row["shift"] or len(y) - len(x) != row["size_change"]:
            raise RuntimeError("incorrect section displacement")
        common = range(max(a["start"], b["start"]), min(a["end"], b["end"]))
        hits = different.intersection(common)
        if not hits <= remaining or len(hits) != sum(row["counts"].values()):
            raise RuntimeError("overlapping or missing layout evidence")
        remaining -= hits
        if shift:
            moved = 0
            for p in hits:
                u, v = p - a["start"], p - b["start"]
                if max(u, v) < min(len(x), len(y)) and x[u] == y[u] and x[v] == y[v]:
                    moved += 1
            key = "intact_move" if x == y else "shifted_match"
            if row["counts"][key] != moved:
                raise RuntimeError("incorrect movement attribution")
        for sample in row["samples"]:
            if sample["offset"] not in hits:
                raise RuntimeError("sample is not a mismatch within both sections")
            for field in sample.get("encodings", []):
                l, r = field["left"], field["right"]
                old = int.from_bytes(left[l["start"]:l["end"]], "little")
                new = int.from_bytes(right[r["start"]:r["end"]], "little")
                if new - old != pair["dwarf"]["table_delta"]:
                    raise RuntimeError("encoded offsets disagree with string table delta")
    if len(remaining) != view["outside_overlap"] or len(remaining) != sum(view["outside"].values()):
        raise RuntimeError("incorrect outside count")
    if sum(view["totals"].values()) != len(different):
        raise RuntimeError("attribution totals disagree with raw count")


def check_linker(pair, left, right, experiment):
    """Read the fixture's payloads independently of the Rust parsers."""
    link = pair["linker"]
    remaining = {i for i, (a, b) in enumerate(zip_longest(left, right)) if a != b}
    for name in ("identifier", "signature"):
        if name not in link:
            continue
        field = link[name]
        locations = []
        for side, raw in (("left", left), ("right", right)):
            loc = field[side]
            start, end = loc["span"]["start"], loc["span"]["end"]
            payload = raw[start:end]
            if not 0 <= start < end <= len(raw) or sha256(payload).hexdigest() != loc["sha256"]:
                raise RuntimeError("wrong linker payload or digest")
            if raw.startswith(b"\x7fELF"):
                # The fixture requests a 20-byte SHA-1 GNU note.
                header = unpack_from("<III4s", raw, start - 16)
                if header != (4, 20, 3, b"GNU\0") or len(payload) != 20:
                    raise RuntimeError("wrong GNU note descriptor")
            else:
                offset = 32
                commands = {}
                for _ in range(unpack_from("<I", raw, 16)[0]):
                    cmd, size = unpack_from("<II", raw, offset)
                    if cmd == 0x1b:
                        commands["identifier"] = (offset + 8, offset + size)
                    elif cmd == 0x1d:
                        pos, length = unpack_from("<II", raw, offset + 8)
                        commands["signature"] = (pos, pos + length)
                    offset += size
                if commands[name] != (start, end) or ("signature" in commands) != ("signature" in link):
                    raise RuntimeError("wrong Mach-O load command or payload")
            locations.append((start, end))
        a, b = locations
        status = "equal" if left[slice(*a)] == right[slice(*b)] else "changed"
        hits = remaining.intersection(range(*a)) if a == b else set()
        if (field["status"] != status or field["at_offsets"] != len(hits)
                or field["first_mismatch"] != min(hits, default=None)):
            raise RuntimeError("payload comparison mismatch")
        remaining -= hits
    if len(remaining) != link["other_bytes"]:
        raise RuntimeError("incorrect non-linker count")
    if pair["id"] == "control":
        if link["code_status"] != "changed":
            raise RuntimeError("linked source edit missed")
        return
    original = pair["id"] == "original"
    expected = [b"alpha", b"bravo"] if original else [b"build"] * 2
    span = experiment["original_path" if original else "mapped_path"]
    for data, root in zip((left, right), expected):
        if data[span["start"]:span["end"]] != b"/src/" + root + b"/linked.rs":
            raise RuntimeError("unexpected embedded path")
    expected_changes = set(range(span["start"] + 5, span["start"] + 10)) if original else set()
    if remaining != expected_changes or link["code_status"] != "unchanged":
        raise RuntimeError("unexpected changes outside linker fields")


def check(tool, target, linked=False):
    def run(*args, expected=0):
        result = subprocess.run([tool, *args], stdout=subprocess.PIPE)
        if result.returncode != expected:
            raise RuntimeError(f"{args[0]} exited {result.returncode}, expected {expected}")
        return result.stdout

    with TemporaryDirectory(prefix="bytewhy-check-") as temp:
        root = Path(temp) / "demo"
        run("demo", *(["--linked"] if linked else []), *target, root)
        report = json.loads((root / "report.json").read_bytes())
        suffix = "" if linked else ".o"
        before = [root / side / ("original" + suffix) for side in ("alpha", "bravo")]
        after = [root / side / ("mapped" + suffix) for side in ("alpha", "bravo")]
        changed = root / "bravo" / ("changed" + suffix)
        experiment = report["linked_experiment" if linked else "experiment"]
        original, mapped, control = report["comparisons"]
        if (original["finding"]["status"] != "confirmed" or experiment["root_bytes"] != 5
                or experiment["unexplained_bytes"] or not mapped["identical"] or control["identical"]):
            raise RuntimeError("fixture controls failed")
        cases = [(original, before), (mapped, after), (control, [after[1], changed])]
        if not linked:
            if control["dwarf"]["text_identical"] is not False:
                raise RuntimeError("source edit missed")
            cases.append((experiment["mapping_effect"], [before[0], after[0]]))
        for pair, paths in cases:
            left, right = (p.read_bytes() for p in paths)
            for side, data in [("left", left), ("right", right)]:
                if sha256(data).hexdigest() != pair[side]["sha256"]:
                    raise RuntimeError("digest mismatch")
            count = sum(a != b for a, b in zip_longest(left, right))
            if count != pair["different_bytes"] or (left == right) != pair["identical"]:
                raise RuntimeError("positional comparison mismatch")
            if linked:
                check_linker(pair, left, right, experiment)
            if count:
                check_layout(pair, left, right)
        gate = ["verify", "--require-unchanged-code", "--before", *before, "--after"]
        summary = run(*gate, *after, "--markdown")
        # Matching edited outputs must still fail the strict check.
        failure = json.loads(run(*gate, changed, changed, "--json", expected=1))
        if (not failure["comparisons"][1]["identical"]
                or failure["verification"]["code_gate"] != "changed"):
            raise RuntimeError("code check missed the source change")
        if b"Code gate **passed**" not in summary or str(root).encode() in summary:
            raise RuntimeError("invalid job summary")
        return summary.decode("utf-8")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("tool", type=Path)
    parser.add_argument("--target")
    parser.add_argument("--linked", action="store_true")
    args = parser.parse_args()
    print(check(args.tool.resolve(), ["--target", args.target] if args.target else [], args.linked), end="")
