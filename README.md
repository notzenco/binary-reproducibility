# bytewhy

**Why did two builds of the same revision produce different bytes?** bytewhy is a local Rust library and CLI. It traces differences to file offsets, sections and debug fields. Supply a second pair of artifacts to check whether your fix worked and whether executable code changed along the way.

Runs offline. Reads regular files. Never executes an input or runs a build command from a report.

**New in 0.5** · [Trace a finding to the bytes](#investigate-a-difference) in an offline report. [Check your own builds in CI](#check-a-rebuild-in-ci) with a redacted job summary and an optional check for executable changes.

[Verification report](examples/linux-x86_64/verify.html) · [CI summary](examples/linux-x86_64/verify.md) · [Linux ELF](examples/linux-x86_64/report.html) · [macOS Mach-O](examples/macos-arm64/report.html) · [JSON contract](docs/architecture.md) · [Measurements](docs/measurements.md)

![A 64-byte reduction in the debug string table shifts 101 references. The selected DW_AT_name field resolves to the same string at two different offsets.](examples/macos-arm64/report.png)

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

### Try it with the included fixture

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

Open the [macOS sample](examples/macos-arm64/report.html) locally. Select **Mapping effect** to see how a shorter build path can move data elsewhere in an object.

1. Under **Debug evidence**, follow `DW_AT_comp_dir` through `__debug_str`. Select `__debug_info` to see a linked reference and both target offsets.
2. Choose **Inspect differences** to zoom to the first retained mismatch touching that reference. The inspector looks for a relocation addend, then the encoded field, then the referenced string.
3. Filter **Byte map** by code, debug information, metadata or other bytes. Counts cover retained ranges. A range that touches different categories on the two sides appears under both. **Zoom** keeps both files on the same absolute offset scale.
4. Use **Link to field**, **Link to range**, **Link to span** or **Link to finding** to reopen a selection. Share just the fragment, such as `#impact/range/3467`, with someone who has the same report. A complete local file URL can reveal your directory name.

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

The [repository workflow](.github/workflows/ci.yml) runs on pushes to `main` and pull requests. It prepares the pinned toolchain and fetches locked dependencies, then runs offline Cargo checks and the controlled experiment on Linux and macOS. It checks the HTML in headless Chrome on Linux. It uploads no build artifacts.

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

### Why did the fix change 2,194 bytes?

**Mapping effect** compares Alpha with itself before and after remapping. The shorter path shifts later data, so a comparison at equal file offsets counts 2,194 differing positions. The table below uses each section's own starting point.

| Section | References that shifted | Bytes changed inside those references |
| --- | ---: | ---: |
| `__debug_info` | 65 | 88 |
| `__apple_names` | 8 | 11 |
| `__apple_namespac` | 12 | 16 |
| `__apple_types` | 16 | 18 |

Replacing only the compilation directory reproduces the entire second `__debug_str` table, shrinking it from 870 to 806 bytes. All 101 offsets moved back by exactly 64 bytes and still point to the same strings. In **Inspect a field**, choose the first shifted `DW_AT_name`. Its target starts at 2965 in A and 2901 in B. Expand **String references** for the counts.

At matching file offsets, **685** differing positions fall inside the shared extent of the replaced string table and **88** inside linked references that stayed in place. The other **1,421** positions lack a field-level explanation. The three Apple tables moved, so their section-relative counts do not enter that sum.

Three sections moved without changing contents. The last 212 bytes also match when aligned to the end of each sample file. The report leaves changes in Mach-O headers and other bytes outside sections without a field-level explanation. The positional count depends on your build path.

### Follow the bytes that moved

Choose **Mapping effect** in the [macOS report](examples/macos-arm64/report.html) and scroll to **Aligned ranges**. The longest shifted match is selected first. All 828 bytes at `[2964, 3792)` in A appear at `[2900, 3728)` in B. Use the menu or arrow buttons to step through adjacent matches and edits.

![A pair of aligned file tracks. A block of 828 matching bytes begins 64 bytes earlier in B.](examples/macos-arm64/alignment.png)

This alignment finds 2,311 matching bytes at shifted offsets. A byte can still match another byte at its original offset, especially in repeated data. Subtracting 2,311 from the 2,194 positional differences would give a meaningless count. Only the original equal-offset comparison determines file identity.

### Linux x86-64 ELF

[HTML](examples/linux-x86_64/report.html) · [JSON](examples/linux-x86_64/report.json) · [Terminal](examples/linux-x86_64/report.txt) · [Verification summary](examples/linux-x86_64/verify.txt)

The two 7,408-byte originals differ only at `[2233, 2238)` in `.debug_str`. In both, the directory field at `[1076, 1080)` contains four zero bytes. The corresponding `.rela.debug_info` record supplies the actual offset. Its addend at `[3904, 3912)` is 100, measured from the string table start at 2064. The resulting directory spans `[2164, 2238)`.

Mapping both directories to `/build` produced two identical 7,344-byte objects. Changing the tab width still changed three bytes in the executable section at offsets 117, 144 and 172. **Mapping effect** shows a 68-byte reduction in string table size and 65 shifted references. Their addends account for 83 changed bytes inside `.rela.debug_info`. The referring `.debug_info` section stayed byte-identical. Eight sections moved intact. The report leaves other layout changes without a field-level explanation.

Of the 2,462 differing file positions in **Mapping effect**, 683 occur in the shared extent of the replaced string table. The relocation records moved, so the 83 changed addend bytes above do not explain equal-offset changes. The report leaves 1,779 positions unexplained.

The ELF sample also shows how to read a **Partial** alignment. It reaches the 64-edit limit. Select **Unresolved** to locate the span the search left open.

### Verify independently

```sh
cmp demo/alpha/fixture.rs demo/bravo/fixture.rs
cmp -l demo/alpha/original.o demo/bravo/original.o
cmp demo/alpha/mapped.o demo/bravo/mapped.o
cmp -l demo/bravo/mapped.o demo/bravo/changed.o
shasum -a 256 demo/*/*.o
```

The two `cmp -l` commands should exit 1. They list one-based positions and octal values. Subtract one from each position to compare with bytewhy. The other two comparisons should exit 0. Your absolute build path can change the original file sizes, hashes and offsets. The report computes them for each run.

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

- The samples were built on macOS 27.3 arm64 with Rust 1.100.0, targeting native Mach-O and cross-compiled `x86_64-unknown-linux-musl` ELF. The x86-64 Linux CLI and 55 tests also ran in an isolated local Linux container on Apple Silicon. The Linux and macOS CLIs produced byte-identical verification JSON, HTML and Markdown for the same ELF inputs. The local container exercised the CLI on prebuilt fixtures. The local checks did not cover native Linux compilation, AArch64 Linux or GNU targets.
- Section analysis covers thin 64-bit Mach-O and little-endian ELF64. Unsupported formats, sectionless ELF, ambiguous names and malformed layouts retain the byte scan with a warning. ELF32, universal binaries and archives have no section analysis.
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
python3 -B scripts/test_report.py target/release/bytewhy --browser google-chrome
```

To reproduce the [measurements](docs/measurements.md), run `python3 -B scripts/benchmark.py --sizes 8 64 320 --runs 5`. The development scripts use the Python standard library. For the HTML check, pass an installed Chrome or Chromium executable to `--browser`. The Rust library and CLI need neither Python nor a browser.

The suite covers raw ranges, ELF and Mach-O layouts, DWARF fields, relocations, Apple lookup tables, malformed inputs, privacy, HTML escaping, exit codes and all four verification outcomes. Apple Silicon runs the native experiment tests. The Linux fixture test needs the pinned `x86_64-unknown-linux-musl` target and skips the build if it is absent.

## License

You can use bytewhy under either the [MIT License](LICENSE-MIT) or the [Apache License, Version 2.0](LICENSE-APACHE). You choose which license applies.

## Contributions

Unless you explicitly state otherwise, you offer any contribution you intentionally submit for inclusion in bytewhy under both licenses above, without additional terms. Recipients can choose either license.
