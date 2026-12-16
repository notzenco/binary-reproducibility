# bytewhy

**Why did two builds of the same revision produce different bytes?** bytewhy is a local Rust library and CLI. It traces differences to file offsets, sections and debug fields. Supply a second pair of artifacts to check whether your fix worked and whether executable code changed along the way.

Runs offline. Reads regular files. Never executes an input or runs a build command from a report.

**New in 0.7** · [Compare linked executables](#compare-linked-executables). Find a Mach-O UUID or GNU build ID, inspect the exact payload offsets and see which differences remain in code or data.

[Linked Mach-O](examples/macos-arm64/linked/report.html) · [Linked ELF](examples/linux-x86_64/linked/report.html) · [CI summary](examples/linux-x86_64/linked/verify.md) · [Section movement](#how-much-of-the-difference-is-just-movement) · [JSON contract](docs/architecture.md) · [Measurements](docs/measurements.md)

![Of 85 differences between two Mach-O executables, 16 are in the UUID, 64 in the signature payload and five in the source path. Executable sections match.](examples/macos-arm64/linked/report.png)

## Quick start

With Rust 1.100.0 and the locked crates cached, run these commands from the checkout. On a new machine, install the [pinned toolchain](rust-toolchain.toml) with rustup and run `cargo fetch --locked` first.

```sh
cargo build --locked --offline --release -j 2
target/release/bytewhy compare build-a/app build-b/app
target/release/bytewhy verify --html \
  --before build-a/app build-b/app \
  --after fixed-a/app fixed-b/app > verification.html
```

Keep A and B in the same order. The compare command exits 1 when the files differ. `verify` exits **0 if the rebuilt pair matches**, **1 if it differs** and **2 on error**. A code change on either side is reported separately, even when the rebuilt pair matches. Use `--json` for structured output or omit the format for a terminal summary. Choose a fresh output file because shell redirection truncates its destination.

Both commands read in blocks by default. Add `--stream` to raise the per-file size limit from 256 MiB to 1 TiB. Wait for builds to finish before comparing files.

```sh
target/release/bytewhy compare --stream --html build-a/app build-b/app > comparison.html
```

## Compare linked executables

Two pairs in the [Linux example](examples/linux-x86_64/linked/report.json) each differ at **25 positions**. In both pairs the GNU build ID accounts for 20. Where are the other five? For the two original builds they spell the difference between `alpha` and `bravo` in a source path. For the edited build they are in `.text`.

Run the [linked fixture](fixture/linked.rs) in a fresh directory. The command builds five executables and writes a standalone report. It never runs the executables.

```sh
cargo run --locked --offline --release -j 2 -- demo --linked demo-linked
```

Open `demo-linked/report.html` locally. Under **Linker evidence**, choose the identifier, then **Inspect mismatch**. Select **Other positions** to locate the embedded path. Compare **Mapped** with **Control** to see how the tool distinguishes the fix from an actual code change.

| Original pair in each sample | Size per file | Identifier | Signature payload | Path | Total differing positions | After remapping |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| [Apple Silicon Mach-O](examples/macos-arm64/linked/report.json) | 473,192 B | 16 | 64 | 5 | 85 | 0 |
| [x86-64 musl ELF](examples/linux-x86_64/linked/report.json) | 433,224 B | 20 | — | 5 | 25 | 0 |

The fixture stores Rust's `file!()` value in program data with debug information disabled. The first mapping replaces the shared parent with `/src`, preserving the different root names without embedding a local checkout path in that value. The second maps each root to `/src/build`. All three names have five letters so the stored path length stays fixed.

- In [Mach-O](examples/macos-arm64/linked/report.txt), `LC_UUID` occupies `[1944, 1960)`. The path differs at `[224421, 224426)` in `__TEXT,__const`. Two 32-byte ranges within the signature payload also differ. The control changes five code bytes and 47 linker field bytes.
- In [ELF](examples/linux-x86_64/linked/report.txt), the ID occupies `[696, 716)`. A note section and a program header point to the same payload, counted once. The path differs at `[17317, 17322)` in `.rodata`. See the [mobile report view](examples/linux-x86_64/linked/mobile.png).

The controlled rebuild confirms the path change and the byte identity of the rebuilt files. It leaves zero differing positions outside the measured paths and linker fields in these samples. The field locations alone cannot tell you how a linker generated an ID. bytewhy compares signature payloads as opaque bytes and does not validate signatures. An equal ID never overrides a file mismatch.

### Verify the result

```sh
cmp demo-linked/alpha/mapped demo-linked/bravo/mapped
target/release/bytewhy verify --require-unchanged-code \
  --before demo-linked/alpha/original demo-linked/bravo/original \
  --after demo-linked/alpha/mapped demo-linked/bravo/mapped
python3 -B scripts/check_rebuild.py target/release/bytewhy --linked
```

The Python check creates another fresh build, reads the load commands or GNU note, recounts mismatches from disk and verifies the payload digests. It also supplies the edited executable on **both** sides of the after pair. The strict check must exit 1 even though those two inputs match.

Native linking uses `cc` on Apple Silicon macOS or GNU Linux. To reproduce the ELF example with the installed x86-64 musl Rust target, run `target/release/bytewhy demo --linked --target x86_64-unknown-linux-musl demo-linked-elf`. This uses the pinned toolchain's `rust-lld`. The compiler is pinned, but the host SDK and native link driver can vary. See **Build inputs & evidence** in the report for the flags and versions.

## Try the debug object fixture

```sh
cargo run --locked --offline --release -j 2 -- demo demo
target/release/bytewhy verify \
  --before demo/alpha/original.o demo/bravo/original.o \
  --after demo/alpha/mapped.o demo/bravo/mapped.o
```

The demo creates a **new** directory containing the five objects, source snapshots and three reports. Open `demo/report.html` locally with JavaScript enabled. The report is self-contained. For the [Linux example](examples/linux-x86_64/report.json), use the installed x86-64 musl target. This works from macOS without a Linux linker because the demo stops at object files.

```sh
cargo run --locked --offline --release -j 2 -- demo --target x86_64-unknown-linux-musl demo-elf
```

By default the demo uses the pinned compiler's host target. The accepted targets are Apple Silicon macOS and x86-64 or AArch64 Linux with GNU or musl. The compiler and requested Rust target must be installed locally. See [tested configurations](#scope-and-limits) for what has been exercised.

## Investigate a difference

Open the [macOS object sample](examples/macos-arm64/report.html) locally. Select **Mapping effect** to see how a shorter build path can move data elsewhere in an object.

![The object report shows 2,194 differing file positions. At offset 4912 both bytes match their counterparts after a 64-byte shift.](examples/macos-arm64/report.png)

1. In **Layout effects**, choose **Intact move**. The selected section moved 64 bytes earlier. **Inspect sample** locates one mismatch even when its full range was omitted. The map labels that single position and shows no preview for it.
2. Choose **Moved reference** to see the field that changed as it moved. **Unresolved** breaks down the positions left over. Use **Section and evidence** to inspect other sections, including those with no shared file offsets.
3. Under **Debug evidence**, follow `DW_AT_comp_dir` through `__debug_str`. Select `__debug_info` to see a linked reference and both target offsets. **Inspect differences** looks for a retained mismatch in the relocation addend, then the encoded field, then the referenced string.
4. Filter **Byte map** by code, debug information, metadata or other bytes. Counts cover retained ranges. A range that touches different categories on the two sides appears under both. **Zoom** keeps both files on the same absolute offset scale.
5. Use **Link to evidence** to reopen the selected example. Share just the fragment, such as `#impact/layout/10`, with someone who has the same report. A complete local file URL can reveal your directory name.

For a local inspection with byte values, run the command below. It exits 1 for these differing inputs. Keep this report private if the bytes are sensitive.

```sh
target/release/bytewhy --html --bytes demo/alpha/original.o demo/bravo/original.o > local.html
```

Select a hex cell or use the arrow keys, Home and End to move both cursors. The preview covers up to 16 bytes of each retained range. The [screenshot](examples/hex-inspector.png) uses synthetic data. The checked-in reports omit paths and byte previews.

## Check a rebuild in CI

To check the demo locally, run

```sh
target/release/bytewhy verify --markdown --require-unchanged-code \
  --before demo/alpha/original.o demo/bravo/original.o \
  --after demo/alpha/mapped.o demo/bravo/mapped.o
```

With bytewhy on the runner's PATH, a GitHub Actions job can run the same check on four artifacts produced by your build steps. The [example summary](examples/linux-x86_64/verify.md) shows the counts and result. Appending to the summary file preserves the command's exit code.

```yaml
- name: Check rebuilt artifacts
  run: |
    bytewhy verify --stream --markdown --require-unchanged-code \
      --before build-a/app build-b/app \
      --after fixed-a/app fixed-b/app >> "$GITHUB_STEP_SUMMARY"
```

| Rebuilt pair | Executable sections from before to after | Default exit | With `--require-unchanged-code` |
| --- | --- | ---: | ---: |
| Identical | Unchanged on both sides | 0 | 0 |
| Identical | Changed or unavailable on either side | 0 | 1 |
| Different | Any result | 1 | 1 |
| Input or comparison error | No result | 2 | 2 |

To exercise the second row, pass `demo/bravo/changed.o` for **both** after arguments. The files match, but the code check catches the tab-width edit. For a two-input check, use `bytewhy compare --markdown A B`. The Markdown format omits paths, section names and byte values and rejects `--paths` and `--bytes`. The CLI only writes the summary to standard output.

The [repository workflow](.github/workflows/ci.yml) runs on pushes to `main` and pull requests. It prepares the pinned toolchain and fetches locked dependencies, then runs offline Cargo checks and both controlled experiments on Linux and macOS. It checks the HTML in headless Chrome on Linux. It uploads no build artifacts.

### Read a verification report

In the [sample](examples/linux-x86_64/verify.json) ([screenshot](examples/linux-x86_64/verify.png)), five differing positions became zero. Select **Before** to inspect the original mismatch, then **After** to compare the rebuilt files. **Inspect mismatch positions** links to the first offset of each retained range. Tab navigates controls, Enter activates buttons and arrow keys operate the menus.

| Mismatch history | What happened at the same file offset |
| --- | --- |
| Cleared | The original bytes differed. The new bytes match or both files now end before this position. |
| Persisted | Both pairs differ and the two byte values stayed the same in A and B. |
| Changed | Both pairs differ and at least one value changed. |
| Introduced | Only the rebuilt pair differs here. |

A shift can move the same data to a different file offset. Code checks therefore compare executable sections at their own starting points, from A to rebuilt A and B to rebuilt B. A missing layout or no recognised code on either side gives **unavailable**. The four files establish the outcome. Confirming why it happened requires independent evidence about what changed during the build.

## What the experiment establishes

The [fixture](fixture/fixture.rs) counts columns with a fixed cost for each tab. The demo invokes the same compiler directly with a cleared environment, the same target, the same relative source and output names, one codegen unit, optimisation level 1 and full debug information. Emitting an object file keeps debug data in the file under test and leaves linking and signing out of the experiment.

### Apple Silicon Mach-O

[HTML](examples/macos-arm64/report.html) · [JSON](examples/macos-arm64/report.json) · [Terminal](examples/macos-arm64/report.txt) · [Mapping effect screenshot](examples/macos-arm64/report.png)

| Pair in the sample | Controlled change | Result |
| --- | --- | --- |
| Original | Build under equal-length roots ending in `alpha` and `bravo` | 5,584 bytes each. Only `[2959, 2964)` in `__DWARF,__debug_str` differs. |
| Mapped | Add `--remap-path-prefix=<root>=/build` to each build | All 5,520 bytes match. Both SHA-256 values start with `356573e0ad75`. |
| Control | Keep the mapped Bravo build settings and change the tab width from 4 to 6 | One byte differs at offset 1200 in `__TEXT,__text`. |

In both originals, the four bytes at `[1894, 1898)` encode the DWARF compilation directory field (`DW_AT_comp_dir`). The field points to the full build root at `[2894, 2964)`. All five differing bytes fall inside that string. After rebuilding, bytewhy resolved the field to `/build` at `[2894, 2900)` in both objects and compared both files directly. No differences remain in the mapped pair.

The control uses the same source filename during compilation. The demo saves the edited source as `bravo/changed.rs` afterwards. The different object shows that path remapping preserved evidence of this program change. The experiment makes no claim about another host, toolchain, linked executable or arbitrary source edit.

### Why did the fix change 2,194 file positions?

**Mapping effect** compares Alpha with itself before and after remapping. The shorter path shifts later data, so a comparison at equal file offsets counts 2,194 differing positions. The table below uses each section's own starting point.

| Section | References that shifted | Bytes changed inside those references |
| --- | ---: | ---: |
| `__debug_info` | 65 | 88 |
| `__apple_names` | 8 | 11 |
| `__apple_namespac` | 12 | 16 |
| `__apple_types` | 16 | 18 |

Replacing only the compilation directory reproduces the entire second `__debug_str` table, shrinking it from 870 to 806 bytes. All 101 offsets moved back by exactly 64 bytes and still point to the same strings. In **Inspect a field**, choose the first shifted `DW_AT_name`. Its target starts at 2965 in A and 2901 in B. Expand **String references** for the counts.

### How much of the difference is just movement?

In the Mach-O sample, **911** of the 2,194 mismatches have matching bytes in both directions after accounting for a section shift. Another 61 involve references that moved and changed. This leaves **449** of the 1,421 positions that the string table and stationary references alone could not account for.

Each row below counts differing **file positions**, once each. Both columns compare Alpha before and after mapping. The separate comparison of the two mapped builds found zero differences on both targets.

| Evidence at the same file offset | Mach-O | ELF |
| --- | ---: | ---: |
| Replaced string table, shared extent | 685 | 683 |
| Linked reference at a fixed offset | 88 | 0 |
| Section moved intact | 382 | 633 |
| Both bytes match after a shift in an edited section | 529 | 422 |
| Section moved and a linked reference changed | 61 | 147 |
| Other content at a fixed section start | 0 | 0 |
| Unresolved | 449 | 577 |
| **Total** | **2,194** | **2,462** |

For example, `__debug_line` moved from `[4912, 5372)` to `[4848, 5308)`. At position 4912 the bytes differ, yet `A[4912] = B[4848]` and `B[4912] = A[4976]`. The whole section matches when compared from its two starts. The [Markdown summary](examples/macos-arm64/layout.md) counts all 347 ranges, including the 91 omitted from the detailed list.

The 449 unresolved positions include 212 in different sections, 61 in a section on only one side, 112 outside sections on both sides and 64 past the end of B. These labels describe where to look. They do not establish why those bytes changed.

### Follow the bytes that moved

Choose **Mapping effect** in the [macOS report](examples/macos-arm64/report.html) and scroll to **Aligned ranges**. The longest shifted match is selected first. All 828 bytes at `[2964, 3792)` in A appear at `[2900, 3728)` in B. Use the menu or arrow buttons to step through adjacent matches and edits.

![A pair of aligned file tracks. A block of 828 matching bytes begins 64 bytes earlier in B.](examples/macos-arm64/alignment.png)

This alignment finds 2,311 matching bytes at shifted offsets. A byte can still match another byte at its original offset, especially in repeated data. Subtracting 2,311 from the 2,194 positional differences would give a meaningless count. Only the original equal-offset comparison determines file identity.

### Linux x86-64 ELF

[HTML](examples/linux-x86_64/report.html) · [JSON](examples/linux-x86_64/report.json) · [Terminal](examples/linux-x86_64/report.txt) · [Verification summary](examples/linux-x86_64/verify.txt)

The two 7,408-byte originals differ only at `[2233, 2238)` in `.debug_str`. In both, the directory field at `[1076, 1080)` contains four zero bytes. The corresponding `.rela.debug_info` record supplies the actual offset. Its addend at `[3904, 3912)` is 100, measured from the string table start at 2064. The resulting directory spans `[2164, 2238)`.

Mapping both directories to `/build` produced two identical 7,344-byte objects. Changing the tab width still changed three bytes in the executable section at offsets 117, 144 and 172.

Under **Mapping effect**, follow `.debug_str`, `.comment` and `.eh_frame` in file order. The string table shrank by 68 bytes. The comment moved 68 bytes earlier, then a gap grew by four bytes. The next section and the later `.rela.debug_info` section moved only 64 bytes earlier.

Select **Moved reference**. The addend at `[3952, 3960)` moved to `[3888, 3896)`. Its value decreased by 68, exactly the change in the string table. Across 65 references, 83 bytes changed within the relocation section. Comparing equal file offsets instead gives 147 mismatches involving both movement and an updated reference. The referring `.debug_info` section stayed byte-identical.

![The ELF report distinguishes a 64-byte move of the relocation section from a 68-byte change in a string offset.](examples/linux-x86_64/layout.png)

The ELF sample reaches the 64-edit limit under **Aligned ranges**. That search is independent of **Layout effects**, which counts every mismatch. All 577 unresolved positions lie outside the overlap of matching sections.

### Verify independently

```sh
cmp demo/alpha/fixture.rs demo/bravo/fixture.rs
cmp -l demo/alpha/original.o demo/bravo/original.o
cmp demo/alpha/mapped.o demo/bravo/mapped.o
cmp -l demo/bravo/mapped.o demo/bravo/changed.o
shasum -a 256 demo/*/*.o
```

The two `cmp -l` commands should exit 1. They list one-based positions and octal values. Subtract one from each position to compare with bytewhy. The other two comparisons should exit 0. Your absolute build path can change the original file sizes, hashes and offsets. The report computes them for each run.

To check an intact move directly on the demo files, use the report to locate the section and read the original bytes with Python. This works with either sample format when the build produced an overlapping intact move.

```sh
python3 - <<'PY'
import json
from pathlib import Path

root = Path("demo")
pair = json.loads((root / "report.json").read_bytes())["experiment"]["mapping_effect"]
row = next(r for r in pair["attribution"]["sections"] if r["counts"]["intact_move"])
section = next(s for s in pair["sections"] if s["name"] == row["name"])
a, b = [(root / "alpha" / name).read_bytes() for name in ("original.o", "mapped.o")]
x, y = section["left"], section["right"]
assert a[x["start"]:x["end"]] == b[y["start"]:y["end"]]
p = next(s["offset"] for s in row["samples"] if s["kind"] == "intact_move")
d = y["start"] - x["start"]
assert d == row["shift"] and a[p] != b[p]
assert a[p] == b[p + d] and b[p] == a[p - d]
print(row["name"], "shift", d, "verified at", p)
PY
```

To see what bytewhy can infer without the build history, run `target/release/bytewhy demo/alpha/original.o demo/alpha/mapped.o`. It reports the changed field, a possible explanation and a rebuild to test it. This comparison exits 1.

## CLI reference

```sh
cargo build --release --locked --offline -j 2
target/release/bytewhy first.o second.o
target/release/bytewhy --json first.o second.o > comparison.json
target/release/bytewhy --html first.o second.o > comparison.html
```

The `compare` subcommand is optional. Use `--` before filenames that resemble options or subcommands. With a custom Cargo target directory, use its `release/bytewhy`.

| Exit | Two-file comparison |
| --- | --- |
| 0 | Every byte matches |
| 1 | Bytes differ, including a length difference |
| 2 | Usage, input or comparison error |

The separate `demo` command returns 0 when it finishes writing the experiment, including any residual differences. It returns 2 on an error. For an ordinary pair, debug-only differences support a hypothesis. Only the fixed demonstration runs a rebuild. The analyser never derives commands from an input file.

Paths and byte previews are omitted by default. Debug evidence shows field names and offsets without printing the decoded strings. `--paths` includes input paths. `--bytes` includes up to 16 bytes per side of a retained range as hex. Both flags also work after `demo`. Review section names, digests and any opted-in material before sharing. The original objects contain local paths even when the reports hide them.

## Scope and limits

- The samples were built on macOS 27.3 arm64 with Rust 1.100.0, targeting native Mach-O and cross-compiled `x86_64-unknown-linux-musl` ELF. The linked reports use 0.7.0. The earlier object reports use 0.6.0. The local suite ran 79 Rust tests on macOS and 72 in an isolated x86-64 Linux container on Apple Silicon. Both CLIs produced byte-identical JSON, HTML and Markdown when comparing the same linked pairs. The container used prebuilt fixtures. Local checks did not cover native Linux compilation, AArch64 Linux or GNU targets.
- Section analysis covers thin 64-bit Mach-O and little-endian ELF64. Unsupported formats, ambiguous names and malformed layouts retain the byte scan with a warning. Sectionless ELF executables can still supply a GNU ID through `PT_NOTE`. Code checks remain unavailable without sections. ELF32, universal binaries and archives have no section analysis.
- Only payloads at identical intervals contribute to the linker position counts. Moved or resized fields can compare equal or changed while contributing zero positions. The layout and linker panels group the same underlying mismatches in different ways. [Parsing rules and limits](docs/architecture.md#linker-fields) explain how incomplete or ambiguous records are handled.
- DWARF analysis covers a subset of little-endian Mach-O and ELF debug information. It checks compilation directory, unit name, producer and direct string references. ELF supports selected x86-64 and AArch64 absolute RELA records. Unsupported encodings, unresolved string relocations and analysis limits produce warnings. The raw verdict remains available.
- The scan reads 256 KiB per file at a time. Format analysis can cache up to 32 MiB of metadata per file, with a warning if that budget runs out. Parser state, alignment and the report also use memory. Sections, previews and alignment can require additional reads. Concurrent changes may go undetected.
- Positions are zero-based and end-exclusive. A single insertion or deletion can align an entire suffix. For more complex changes, bytewhy looks for matching spans and shows one possible alignment. Repeated data can admit several. The search stops after 64 edits or when no anchor is found in the next 16 KiB. Unresolved spans remain visible.
- The scan counts every mismatch. Terminal output lists eight ranges at most. JSON and HTML keep up to 256 including the largest, with exact totals and an omission count. Verification also retains the first 64 runs per history category with exact totals.
- See the [architecture and JSON contract](docs/architecture.md) for matching rules and [measured runtime and memory](docs/measurements.md) for the cost of scanning a fragmented pair.

## Where diffoscope fits

For nested packages and detailed format-specific inspection, use diffoscope. bytewhy focuses on the narrower question of whether a controlled build change accounts for observed bytes. The fixture rebuild and the source-change control supply that evidence.

diffoscope was unavailable on the measurement host. No side-by-side result or speed comparison is claimed. With it installed, these commands use the same objects.

```sh
diffoscope demo/alpha/original.o demo/bravo/original.o
diffoscope demo/alpha/mapped.o demo/bravo/mapped.o
diffoscope demo/bravo/mapped.o demo/bravo/changed.o
```

## Development checks

```sh
cargo fmt --all --check
cargo clippy --locked --offline --all-targets -j 2 -- -D warnings
cargo test --locked --offline -j 2 -- --test-threads=2
cargo build --locked --offline --release -j 2
python3 -B scripts/test_benchmark.py
python3 -B scripts/check_rebuild.py target/release/bytewhy
python3 -B scripts/check_rebuild.py target/release/bytewhy --linked
python3 -B scripts/test_report.py target/release/bytewhy --browser google-chrome
```

To reproduce the [measurements](docs/measurements.md), run `python3 -B scripts/benchmark.py --sizes 8 64 320 --runs 5`. The development scripts use the Python standard library. For the HTML check, pass an installed Chrome or Chromium executable to `--browser`. The Rust library and CLI need neither Python nor a browser.

The suite covers raw ranges, ELF and Mach-O layouts, DWARF fields, relocations, Apple lookup tables, malformed inputs, privacy, HTML escaping, exit codes and all four verification outcomes. It checks 500 generated section pairs. The Python rebuild check independently recounts fixture mismatches, checks both directions of movement and reads sampled encodings. Apple Silicon runs the native experiment tests. The Linux fixture test needs the pinned `x86_64-unknown-linux-musl` target and skips the build if it is absent.

## License

You can use bytewhy under either the [MIT License](LICENSE-MIT) or the [Apache License, Version 2.0](LICENSE-APACHE). You choose which license applies.

## Contributions

Unless you explicitly state otherwise, you offer any contribution you intentionally submit for inclusion in bytewhy under both licenses above, without additional terms. Recipients can choose either license.
