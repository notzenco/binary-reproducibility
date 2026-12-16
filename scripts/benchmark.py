"""Measure the local release CLI on deterministic files, with no network access."""

import argparse
import json
import os
from pathlib import Path
import platform
from statistics import median
import subprocess
import sys
from tempfile import TemporaryDirectory
from time import perf_counter_ns

MIB = 1024 * 1024


def build():
    result = subprocess.run(
        ["cargo", "build", "--locked", "--offline", "--release", "-j", "2",
         "--bin", "bytewhy", "--message-format=json"],
        cwd=Path(__file__).resolve().parents[1], check=True, stdout=subprocess.PIPE,
    )
    for message in result.stdout.splitlines():
        item = json.loads(message)
        if item.get("executable") and item["target"]["name"] == "bytewhy":
            return item["executable"]
    raise RuntimeError("Cargo returned no release executable")


def cases(root, size):
    a, b = root / "a", root / "b"
    block = bytes(range(128)) * (MIB // 128)
    with a.open("wb") as out:
        for _ in range(size // MIB):
            out.write(block)
    with b.open("wb") as out:
        for _ in range(size // MIB):
            out.write(block)
    yield "identical", [a, b], 0
    with b.open("r+b") as out:
        out.seek(size - 1)
        out.write(b"\xff")
    yield "one_byte", [a, b], 1
    yield "verify", ["verify", "--before", a, b, "--after", a, a], 0

    fragment = bytearray(block)
    fragment[::2] = bytes([255]) * (MIB // 2)
    with b.open("wb") as out:
        for _ in range(size // MIB):
            out.write(fragment)
    yield "fragmented", [a, b], size // 2

    # Distinct insertions with total shift 84, less than the 128-byte period.
    # No positions from the first insertion onwards can match.
    first = size // 4 - 5
    with a.open("rb") as src, b.open("wb") as dest:
        for stop, extra in [(first, b"\xf1" * 37), (3 * size // 4 + 3, b"\xf2" * 47), (size, b"")]:
            while src.tell() < stop:
                dest.write(src.read(min(stop - src.tell(), MIB)))
            dest.write(extra)
    yield "shifted", [a, b], size - first + 84


def measure(command, output, status):
    with output.open("wb") as dest:
        actions = [(os.POSIX_SPAWN_DUP2, dest.fileno(), 1)]
        start = perf_counter_ns()
        pid = os.posix_spawn(command[0], command, os.environ, file_actions=actions)
        _, code, usage = os.wait4(pid, 0)
        elapsed = perf_counter_ns() - start
    if os.waitstatus_to_exitcode(code) != status:
        raise RuntimeError(f"unexpected exit status for {command[1]}")
    return elapsed, usage.ru_maxrss * (1024 if sys.platform == "linux" else 1)


def benchmark(tool, sizes, runs):
    version = subprocess.check_output([tool, "--version"], text=True).strip()
    results = []
    for mib in sizes:
        with TemporaryDirectory(prefix="bytewhy-benchmark-") as temp:
            output = Path(temp) / "report.json"
            for name, args, expected in cases(Path(temp), mib * MIB):
                files = [p for p in args if isinstance(p, Path)]
                total = sum(p.stat().st_size for p in files)
                command = [tool, *map(str, args), "--json"]
                if any(p.stat().st_size > 256 * MIB for p in files):
                    command.append("--stream")
                timings, peaks = [], []
                for index in range(runs + 1):
                    elapsed, peak = measure(command, output, int(expected != 0))
                    payload = output.read_bytes()
                    if index == 0:
                        reference = payload
                        report = json.loads(payload)
                        pair = report["comparisons"][-1]
                        if pair["different_bytes"] != expected:
                            raise RuntimeError(f"incorrect mismatch count for {name}")
                        if name == "verify" and report["verification"]["cleared"]["bytes"] != 1:
                            raise RuntimeError("incorrect verification history")
                        if name == "fragmented" and pair["range_count"] != expected:
                            raise RuntimeError("incorrect range count")
                        if name == "shifted" and not version.startswith("bytewhy 0.3."):
                            view = pair["alignment"]
                            if not view["complete"] or view["edit_count"] != 2 or view["matched_bytes"] != mib * MIB:
                                raise RuntimeError("incorrect alignment")
                        continue
                    if payload != reference:
                        raise RuntimeError(f"non-deterministic report for {name}")
                    timings.append(elapsed)
                    peaks.append(peak)
                results.append({
                    "case": name, "left_mib": mib, "input_bytes": total,
                    "different_bytes": expected, "elapsed_ns": timings,
                    "median_ms": round(median(timings) / 1e6, 3),
                    "mib_per_second": round(total / MIB * 1e9 / median(timings), 1),
                    "peak_rss_bytes": max(peaks), "json_bytes": len(reference),
                })
    return {"tool": version, "system": sys.platform, "machine": platform.machine(),
            "runs": runs, "results": results}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--sizes", type=int, nargs="+", default=[8, 64], metavar="MIB")
    parser.add_argument("--runs", type=int, default=5)
    args = parser.parse_args()
    if sys.platform not in ("darwin", "linux") or not hasattr(os, "wait4"):
        parser.error("the benchmark needs macOS or Linux with wait4")
    if args.runs < 1 or min(args.sizes) < 1:
        parser.error("sizes and runs must be positive")
    print(json.dumps(benchmark(build(), args.sizes, args.runs), indent=2))


if __name__ == "__main__":
    main()
