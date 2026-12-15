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

The positional scan takes linear time. The file API keeps the two buffers and bounded report state. The slice API borrows its inputs. The first 256 runs are retained unless a later run is strictly larger than every previous run, in which case it replaces the last retained run. Ties prefer the earliest largest run.

## Following a reference

[The DWARF reader](../src/dwarf.rs) uses `gimli` to walk compilation units and their abbreviation tables in little-endian Mach-O inputs. It records the file interval consumed by each string field. Direct `DW_FORM_strp` and `DW_FORM_line_strp` offsets resolve into the corresponding string section. Inline `DW_FORM_string` values live in the field itself. Resolved strings are compared as bytes and never copied into the report.

The reader pairs compilation units in file order and requires equal unit counts. It pairs root attributes by name within each unit. These include the directory (`DW_AT_comp_dir`), compilation unit name (`DW_AT_name`) and compiler description (`DW_AT_producer`). This is a positional pairing heuristic. Reordered units can give misleading matches. For direct references, both fields must also share their offset within `__debug_info`, tag, attribute name, width and target section.

[The Apple lookup table reader](../src/dwarf/apple.rs) follows HASH v1 key chains in `__apple_names`, `__apple_namespac`, `__apple_types` and `__apple_objc`. It accepts ordered contiguous chains and fixed-width data atoms of 1, 2, 4 or 8 bytes. It resolves only the keys as string offsets, skipping the associated records. Key counts and section-relative field positions must match across the pair.

A shifted reference has a different target offset and the same string bytes. To link it to a directory change, bytewhy first checks whether replacing just one compilation directory reproduces the **entire** second `__debug_str` table. The prefix and suffix, including the terminator, must match. A linked reference must point past that directory in both tables and move by exactly the table size change. This test says nothing about bytes outside those fields or the two strings being compared.

### Bounds and partial results

- Per input, the reader accepts up to 16 MiB of `__debug_info`, 1 MiB of `__debug_abbrev`, 1,024 units, 64 distinct abbreviation table offsets and a combined budget of one million entries and attributes. It allows 65,536 string fields, 65,536 debug info relocations and 16 KiB per resolved string.
- Each Apple table allows 65,536 buckets, hashes and keys apiece, and up to 32 atom descriptors. The report retains up to 48 paired unit attributes and four shifted references per section.
- Indexed, indirect and supplementary string forms, conflicting relocations, unsupported layouts and exhausted budgets can prevent field analysis. Check `dwarf.warnings` for partial results. Independent tables and the original byte scan remain available when a reader fails.

## Evidence and presentation

For an ordinary pair, a changed compilation directory, producer or unit name can support a hypothesis. The finding describes possible inputs and a verification step. A matching code section alone cannot establish reproducibility.

[The demo](../src/experiment.rs) is the only build entry point. It uses a compiled-in fixture, checks the installed rustc release, commit and host, and runs five sequential compiler invocations. Each object is captured once. The same snapshots supply the three build comparisons and the additional comparison of Alpha before and after mapping.

Path evidence requires `DW_AT_comp_dir` to resolve to both complete build roots at matching file intervals. The original ranges must be complete and overlap the roots. Both rebuilt objects must resolve the field to `/build` and match byte for byte. Only the overlap is attributed. If the evidence is incomplete, the original differences stay unexplained.

[The renderers](../src/render.rs) use one serialisable report. The HTML embeds escaped JSON, assigns file-derived text through DOM text nodes, and loads no external resources. Reports contain no timing data or generation timestamps.

## JSON v1

Use [the sample](../examples/macos-arm64/report.json) as a complete example. Consumers should check `schema_version`, tolerate additional fields and use structured data instead of parsing the explanation text.

| Field | Meaning |
| --- | --- |
| `tool_version` | Version of bytewhy that produced the report. Added in 0.2.0. |
| `comparisons[].id` | `pair` for a local comparison, or `original`, `mapped`, `control` in demo order |
| `left`, `right` | Size in bytes, lowercase SHA-256, format and nullable warning. Path is opt-in. |
| `identical`, `different_bytes` | Whole-file verdict and exact positional count |
| `range_count`, `range_limit`, `omitted_ranges` | Total boundary-split runs, retention limit and excluded runs |
| `ranges[]` | Each side is null past EOF or has `start`, `end`, `region` and an optional `preview` limited by `hex_byte_limit`. |
| `sections[]` | Section name, nullable left and right bounds, status, relative mismatch count and nullable relative `first_change`. Status is `unchanged`, `moved`, `changed`, `moved_and_changed`, `added` or `removed`. |
| `single_edit` | Null or an insertion or deletion with offset and length, transforming left to right |
| `finding` | Status of `observation`, `hypothesis`, `confirmed` or `unexplained`, and a human-readable explanation. A DWARF hypothesis can include `subject`, `alternative` and `verification`. |
| `dwarf` | Optional per comparison. Unit count, paired attributes, reference groups, nullable `text_identical`, count of intact moves and warnings. |
| `dwarf.attributes[]` | One-based unit, field name, whether its string changed and a location per side. Each location includes the encoded `field`, resolved `string` excluding NUL, target `section` and section-relative string `offset`. |
| `dwarf.references[]` | Per section, `compared` pairs, `changed_targets`, `shifted` references, `shifted_bytes` within those fields, `linked` shifts and bounded `samples`. |
| `dwarf.table_delta`, `dwarf.table_unit` | Signed right minus left table length and the unit whose directory accounts for the table change. Both are null without a match. Zero means the replacement preserves length. |
| `dwarf.linked_references` | Sum of `linked` across all groups. Counts fields, including multiple references to one string. |
| `experiment` | Demo only. Compiler, target, shared flags, mapping, source hashes, change, full-string match intervals, observed root overlap and unexplained original byte count. |
| `experiment.mapping_effect` | Additional comparison with ID `impact`. Keeps the three existing `comparisons` in their original order. |

All intervals are half-open. Add `first_change` to each present section's start to locate the first relative difference. If that sum equals the end of the shorter section, its contents ended there.
