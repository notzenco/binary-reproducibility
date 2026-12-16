# Streaming comparison measurements

On an Apple M5 Max with 128 GiB of memory, verifying four 64 MiB inputs peaked at **3.06 MiB** of resident memory in bytewhy 0.4.0, down from **258.06 MiB** in 0.3.0. The 320 MiB verification used the same peak as the 64 MiB run. These are warm-cache measurements on synthetic raw files. Real executables can require additional reads and memory for section and debug analysis.

## Repeat the run

From the repository root, with the locked crates cached and Python 3.9 or later, run

```sh
python3 -B scripts/benchmark.py --sizes 8 64 320 --runs 5 > results.json
```

The [benchmark](../scripts/benchmark.py) builds the release CLI offline with two workers. It needs temporary space for two files at the largest size, plus the Cargo build. Use `--sizes 8 --runs 3` for a quick check. The script uses the Python standard library and POSIX process accounting. The timings here were collected on macOS 27.3 arm64 with Python 3.14 and rustc 1.100.0.

## 64 MiB per input

| Workload | 0.3.0 median | 0.4.0 median | 0.3.0 peak RSS | 0.4.0 peak RSS |
| --- | ---: | ---: | ---: | ---: |
| Identical | 54.116 ms | 48.749 ms | 129.98 MiB | 2.55 MiB |
| Last byte changed | 69.975 ms | 47.523 ms | 129.98 MiB | 2.55 MiB |
| Four-input verification | 192.717 ms | 90.766 ms | 258.06 MiB | 3.06 MiB |
| Every other byte changed | 103.035 ms | 82.935 ms | 130.20 MiB | 2.84 MiB |
| Two insertions | 76.617 ms | 72.135 ms | 130.00 MiB | 2.61 MiB |

[0.3.0 measurements](benchmarks/0.3.0-macos-arm64.json) · [0.4.0 measurements](benchmarks/0.4.0-macos-arm64.json)

The baseline used the release executable from commit `3f1399c` and the same benchmark function at 8 and 64 MiB. Version 0.3.0 rejects inputs above 256 MiB. Version 0.4.0 also finds the two inserted spans and verifies that all original bytes still appear in order. That extra work can cost time. An earlier 0.4.0 build took 78.816 ms on the 64 MiB insertion case, slightly above the baseline. The 8 MiB last-byte case also took slightly longer in the recorded run. Individual timing differences depend on cache state, scheduling and other activity on the host.

## 320 MiB per input with `--stream`

| Workload | Median | Logical input MiB/s | Peak RSS | JSON bytes |
| --- | ---: | ---: | ---: | ---: |
| Identical | 232.605 ms | 2,751.4 | 2.55 MiB | 1,003 |
| Last byte changed | 221.385 ms | 2,890.9 | 2.55 MiB | 1,283 |
| Four-input verification | 475.541 ms | 2,691.7 | 3.06 MiB | 3,037 |
| Every other byte changed | 408.329 ms | 1,567.4 | 2.73 MiB | 63,872 |
| Two insertions | 365.464 ms | 1,751.2 | 3.66 MiB | 3,028 |

The fragmented pair has 167,772,160 differing positions in 167,772,160 separate ranges. The report retains 256 ranges and counts 167,771,904 omissions. With no matching 16-byte anchor in the search window, alignment is partial. The positional scan still covers the entire file.

## What is measured

- A repeats bytes 0 through 127. B starts identical. The last-byte case replaces the final byte with 255. Verification uses that pair before and the same A file for both after arguments, so one mismatch clears. All four file arguments are read.
- The fragmented case replaces every even offset with 255. The shifted case inserts 37 bytes five bytes before the first quarter and 47 bytes three bytes past the third quarter of the original. Its right input is 84 bytes larger.
- Each row excludes one warm-up and measures five consecutive CLI processes. The timer starts before `posix_spawn` and stops after `wait4`. It includes startup, comparisons, SHA-256 and JSON output to a temporary file. Building the CLI, preparing input data and validating JSON are outside the timer. The script checks exit status, mismatch counts and byte-for-byte repeatability of the output.
- Peak RSS is the largest child-process `ru_maxrss` across the five measured runs. It excludes the Python driver. Throughput divides the sum of file sizes across arguments by median wall time. Extra reads for alignment and analysis do not increase that numerator. The resulting rate measures application throughput with cached files.
- These measurements cover sizes up to 320 MiB plus the insertions. The 1 TiB option is a size guard. Performance at that size and on other hosts remains unmeasured.

## Linked executables in 0.7.0

The [individual timings and input hashes](benchmarks/0.7.0-linked-macos-arm64.json) cover the original executable pairs from the [linked demo](../README.md#compare-linked-executables). These measurements used the 0.7.0 release CLI on an Apple M5 Max running macOS 27.3 arm64 with Rust 1.100.0.

| Input pair | Size per input | Median elapsed | Peak RSS | JSON bytes |
| --- | ---: | ---: | ---: | ---: |
| Apple Silicon Mach-O | 473,192 B | 4.429 ms | 4.25 MiB | 14,218 |
| x86-64 musl ELF | 433,224 B | 3.666 ms | 4.52 MiB | 12,060 |

These small, warm-cache comparisons include process startup and JSON output to a temporary file. Both used the same macOS CLI. Each row excludes one warm-up, then reports the median elapsed time and highest resident memory across 11 processes. Every measured report matched its warm-up byte for byte. Build time is excluded.

After building the release CLI and generating `demo-linked` and `demo-linked-elf` as in the README, run the following from the repository root.

```sh
python3 -B - <<'PY'
from pathlib import Path
from statistics import median
from tempfile import TemporaryDirectory
import sys

sys.path.insert(0, "scripts")
from benchmark import measure

with TemporaryDirectory() as tmp:
    output = Path(tmp) / "result.json"
    for root in ("demo-linked", "demo-linked-elf"):
        args = ["target/release/bytewhy", "--json", f"{root}/alpha/original", f"{root}/bravo/original"]
        measure(args, output, 1)
        reference = output.read_bytes()
        times, peaks = [], []
        for _ in range(11):
            elapsed, peak = measure(args, output, 1)
            assert output.read_bytes() == reference
            times.append(elapsed)
            peaks.append(peak)
        print(root, median(times) / 1e6, "ms", max(peaks) / 2**20, "MiB", len(reference), "bytes")
PY
```
