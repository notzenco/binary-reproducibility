# Local measurements

Measured bytewhy 0.3.0 on 16 December 2026 with an Apple M5 Max, 128 GiB of memory, macOS 27.3 arm64, rustc 1.100.0 and the release profile. Compilation of bytewhy is excluded. These are local observations with warm filesystem caches. No comparison across machines is implied.

| Workload | Input sizes | Wall time | Maximum resident set size |
| --- | --- | ---: | ---: |
| Original pair with DWARF analysis, JSON | 2 × 5,616 B | 3.92 ms median | 2,277,376 B |
| Verify original and remapped pairs, JSON | 2 × 5,616 B and 2 × 5,520 B | 3.75 ms median | 2,473,984 B |
| Fragmented raw pair, JSON | 2 × 67,108,864 B | 0.11 s | 136,527,872 B |
| Complete demo in a fresh directory, including five compiler calls and all reports | 2 × 5,616 B original and 3 × 5,520 B mapped or edited | 0.26 s | 90,816,512 B |

Both small comparisons fell below the display precision of `/usr/bin/time -l`. Each elapsed time is the median of 21 sequential CLI launches measured with Python's `time.perf_counter_ns()`, including process startup and JSON output to the null device. The memory measurements used separate invocations. Process startup and scheduling introduce enough noise that the median ordering here says little about relative algorithm costs. The other rows are individual `/usr/bin/time -l` readings. The demo's reported peak includes compiler work and should not be read as a sum of concurrent processes.

The [Mach-O sample report](../examples/macos-arm64/report.json) used a shorter directory path than the timed demo, giving 5,584-byte originals. All rows with compiler-generated objects above use the timed demo's files.

The large input on the left contained zeros. On the right, even offsets held 1 and odd offsets held 0. The result counted 33,554,432 one-byte ranges, retained 256, and reported 33,554,176 omitted. The JSON output occupied 63,023 bytes. Input buffers dominate peak memory.

## Repeat the measurements on macOS

Build once with `cargo build --locked --offline --release -j 2`. With the default Cargo target directory and Python 3 available, run the following from the repository root. The temporary directory is removed when the script exits.

```sh
python3 - <<'PY'
from pathlib import Path
from statistics import median
from subprocess import DEVNULL, run
from tempfile import TemporaryDirectory
from time import perf_counter_ns
import json

tool = "target/release/bytewhy"
with TemporaryDirectory() as temp:
    root = Path(temp)
    demo = root / "run"
    run(["/usr/bin/time", "-l", tool, "demo", demo], stdout=DEVNULL, check=True)
    pair = [tool, "--json", demo / "alpha/original.o", demo / "bravo/original.o"]
    print("Original size", pair[2].stat().st_size)
    verify = [tool, "verify", "--json", "--before", *pair[2:], "--after",
              demo / "alpha/mapped.o", demo / "bravo/mapped.o"]
    print("Mapped size", verify[-1].stat().st_size)
    for args, expected in [(pair, 1), (verify, 0)]:
        times = []
        for _ in range(21):
            start = perf_counter_ns()
            process = run(args, stdout=DEVNULL)
            times.append((perf_counter_ns() - start) / 1e6)
            assert process.returncode == expected
        print(args[1], "median ms", median(times))
        assert run(["/usr/bin/time", "-l", *args], stdout=DEVNULL).returncode == expected
    a, b = root / "a", root / "b"
    with a.open("wb") as left, b.open("wb") as right:
        for _ in range(64):
            left.write(bytes(1048576))
            right.write(bytes([1, 0]) * 524288)
    out = root / "large.json"
    with out.open("wb") as dest:
        result = run(["/usr/bin/time", "-l", tool, "--json", a, b], stdout=dest)
    assert result.returncode == 1
    data = json.loads(out.read_text())["comparisons"][0]
    print(data["range_count"], data["omitted_ranges"], out.stat().st_size)
PY
```
