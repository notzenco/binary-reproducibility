# How bytewhy reaches a verdict

## The library has no build step at comparison time

```rust
use bytewhy::{Options, Report, compare_bytes};

let comparison = compare_bytes(b"abc", b"aXbc", Options::default());
assert!(!comparison.identical);
assert_eq!(comparison.single_edit.as_ref().unwrap().offset, 1);
let report = Report::pair(comparison);
let json = report.json().unwrap();
let html = report.html().unwrap();
assert!(json.contains("insertion"));
assert!(html.starts_with("<!doctype html>"));
```

[The library](../src/lib.rs) also exposes `compare_files` for two regular files. It checks file type and length, reads each file once per comparison, and reports a size change during reading as an error. Concurrent edits of the same length can go undetected. SHA-256 identifies the captured inputs. A direct byte scan decides equality.

[Layout parsing](../src/layout.rs) uses the low-level Mach-O reader in `object`. It consumes the declared load commands, validates file-backed section bounds and rejects overlaps or ambiguous names. Header and load commands, inter-section gaps and trailing data complete the partition. A gap may contain non-padding data. Trailing bytes can include symbols or relocations. The parser does not validate those structures. Empty and zero-fill sections contribute no file bytes.

Section matching uses the exact segment and section names. Names must be printable ASCII without spaces or commas. The limits are 4,096 commands and 256 declared sections per file. On failure the affected input becomes one raw region. If either layout is unavailable, the paired section table is empty. File-level ranges still label each available side.

## Two coordinate systems

[The scan](../src/diff.rs) compares equal file offsets and splits mismatching runs at every boundary in either file, including EOF. An unmatched tail counts once. A common prefix and a matching shifted suffix can also identify a possible single insertion or deletion. Repeated bytes can admit multiple alignments. The algorithm uses the longest common prefix.

A second comparison starts at each matched section's own offset. Identical contents at different offsets count as a move. This can produce many positional differences and zero section-relative differences. Never add the two counts. No bytes are stripped or normalised.

Time is linear in input bytes plus bounded section indexing. The file API keeps the two buffers and bounded report state. The slice API borrows its inputs. The first 256 runs are retained unless a later run is strictly larger than every previous run, in which case it replaces the last retained run. Ties prefer the earliest largest run.

## Evidence and presentation

[The demo](../src/experiment.rs) is the only build entry point. It uses a compiled-in fixture, checks the installed rustc release, commit and host, and runs five sequential compiler invocations. It compares original, remapped and edited objects. Path evidence requires paired whole-root matches at corresponding debug offsets, a complete set of original ranges, a positive overlap, the mapped string in both new objects and byte identity after remapping. Only the overlap is attributed. If the evidence is incomplete, the original differences stay unexplained.

[The renderers](../src/render.rs) use one serialisable report. The HTML embeds escaped JSON, assigns file-derived text through DOM text nodes, and loads no external resources. Reports contain no timing data or generation timestamps.

## JSON v1

Use [the sample](../examples/macos-arm64/report.json) as a complete example. Consumers should check `schema_version`, tolerate additional fields and use structured data instead of parsing the explanation text.

| Field | Meaning |
| --- | --- |
| `comparisons[].id` | `pair` for a local comparison, or `original`, `mapped`, `control` in demo order |
| `left`, `right` | Size in bytes, lowercase SHA-256, format and nullable warning. Path is opt-in. |
| `identical`, `different_bytes` | Whole-file verdict and exact positional count |
| `range_count`, `range_limit`, `omitted_ranges` | Total boundary-split runs, retention limit and excluded runs |
| `ranges[]` | Each side is null past EOF or has `start`, `end`, `region` and an optional `preview` limited by `hex_byte_limit`. |
| `sections[]` | Section name, nullable left and right bounds, status, relative mismatch count and nullable relative `first_change`. Status is `unchanged`, `moved`, `changed`, `moved_and_changed`, `added` or `removed`. |
| `single_edit` | Null or an insertion or deletion with offset and length, transforming left to right |
| `finding` | Status of `observation`, `hypothesis`, `confirmed` or `unexplained`, and a human-readable explanation |
| `experiment` | Demo only. Compiler, target, shared flags, mapping, source hashes, change, full-string match intervals, observed root overlap and unexplained original byte count. |

All intervals are half-open. Add `first_change` to each present section's start to locate the first relative difference. If that sum equals the end of the shorter section, its contents ended there.
