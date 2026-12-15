# bytewhy

**Two builds of the same Rust source differed by five bytes.** All five were in the directory name stored in debug information. Rebuilding with a common path produced identical objects. Changing one constant still changed the machine code.

bytewhy is a local Rust library and CLI for tracing byte differences back to build inputs. It reads the original bytes and never executes either input.

**New in v0.2** · Follow a Mach-O debug field to the string it references. In the sample below, shortening one path shifted 101 references and moved three sections intact. All 48 bytes of machine code stayed the same.

[Standalone HTML](examples/macos-arm64/report.html) · [JSON v1](examples/macos-arm64/report.json) · [Terminal output](examples/macos-arm64/report.txt) · [Architecture](docs/architecture.md)

![Mapping effect in the offline report. The debug string table shrank by 64 bytes. The byte map shows 2,194 differing file positions and matching machine code.](examples/macos-arm64/report.png)

## Reproduce the result

The complete experiment was tested on Apple Silicon macOS with rustup and Rust 1.100.0. The toolchain is pinned in [rust-toolchain.toml](rust-toolchain.toml). With the toolchain and locked crates already cached, run this from the project root.

```sh
cargo run --locked --offline --release -j 2 -- demo demo
```

For a new development machine, install the pinned toolchain and populate Cargo's cache with `cargo fetch --locked` before working offline. The demo needs a new output directory each time. Use `demo-2` for a second run. It leaves the five objects, source snapshots and three reports there. Open `demo/report.html` locally in a browser with JavaScript enabled. The HTML file contains everything it needs.

Start with **Original**, then check **Mapped** and **Control**. Select **Mapping effect** to see what changed within one build root. Choose a section and a range to compare both files on the same scale. Tab moves between controls, Enter activates buttons and the native menus support arrow keys. Expand **Build inputs & evidence** for the compiler revision, flags, source digests and path offsets.

## What the experiment establishes

The [fixture](fixture/fixture.rs) counts columns with a fixed cost for each tab. The demo invokes the same compiler directly with a cleared environment, the same target, the same relative source and output names, one codegen unit, optimisation level 1 and full debug information. Emitting a Mach-O object keeps debug data in the file under test and leaves linking and signing out of the experiment.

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

Three sections moved without changing contents. The last 212 bytes also match when aligned to the end of each sample file. The report leaves changes in Mach-O headers and other bytes outside sections without a field-level explanation. The positional count depends on your build path.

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

## Compare your own files

```sh
cargo build --release --locked --offline -j 2
target/release/bytewhy first.o second.o
target/release/bytewhy --json first.o second.o > comparison.json
target/release/bytewhy --html first.o second.o > comparison.html
```

With a custom Cargo target directory, use its `release/bytewhy`. Choose output files distinct from the inputs. Shell redirection truncates its destination before the program starts.

| Exit | Two-file comparison |
| --- | --- |
| 0 | Every byte matches |
| 1 | Bytes differ, including a length difference |
| 2 | Usage, input or comparison error |

The separate `demo` command returns 0 when it finishes writing the experiment, including any residual differences. It returns 2 on an error. For an ordinary pair, debug-only differences support a hypothesis. Only the fixed demonstration runs a rebuild. The analyser never derives commands from an input file.

Paths and byte previews are omitted by default. Debug evidence shows field names and offsets without printing the decoded strings. `--paths` includes input paths. `--bytes` includes up to 16 bytes per side of a retained range as hex. Both flags also work after `demo`. Review section names, digests and any opted-in material before sharing. The original objects contain local paths even when the reports hide them.

## Scope and limits

- Tested on macOS 27.3, arm64. Section analysis targets thin 64-bit Mach-O. Unsupported formats and malformed layouts keep the byte scan with a warning. ELF, universal binaries and archives have no section analysis in this release.
- DWARF analysis covers a subset of little-endian Mach-O debug information. It checks compilation directory, unit name, producer and direct string references. Unsupported encodings, pending relocations on string fields and analysis limits produce warnings. The raw verdict remains available.
- Each regular file can be up to 256 MiB. Both files are held in memory. Compare stable files after the build completes.
- Positions are zero-based and end-exclusive. Insertions can shift many bytes. A separate single-edit explanation appears when one insertion or deletion aligns the entire suffix. There is no general edit-distance solver.
- The scan counts every mismatch. Terminal output lists eight ranges at most. JSON and HTML keep up to 256 including the largest, with exact totals and an omission count. Sections are also compared at their own offsets to identify movement.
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
```

The tests cover raw ranges, section moves and edits, omissions, error exits, HTML escaping, privacy, DWARF fields, Apple lookup tables and the rebuild evidence. Native experiment tests run only on Apple Silicon macOS.

## License

You can use bytewhy under either the [MIT License](LICENSE-MIT) or the [Apache License, Version 2.0](LICENSE-APACHE). You choose which license applies.

## Contributions

Unless you explicitly state otherwise, you offer any contribution you intentionally submit for inclusion in bytewhy under both licenses above, without additional terms. Recipients can choose either license.
