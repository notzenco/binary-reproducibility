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

## Reading files

[The library](../src/lib.rs) exposes `compare_files` and `verify_files` with a 256 MiB limit per regular file. The CLI flag `--stream` selects `compare_files_streaming` or `verify_files_streaming`, raising that limit to 1 TiB per input on 64-bit hosts. All four entry points use the same [block reader](../src/input.rs). The slice APIs borrow their inputs directly.

The reader feeds each file's SHA-256 calculation and the positional comparison from the same 256 KiB blocks. Verification also updates mismatch history while all four blocks are available. A mismatch can continue across block boundaries. The direct byte scan decides equality.

Format readers use a per-file cache for up to 32 MiB of requested metadata. Distinct offset and length pairs count separately, even if their intervals overlap. The reader checks the budget before allocation and reports partial analysis in the file warning when it runs out. Parser structures, alignment buffers and report state use additional memory. Slice inputs need no metadata cache.

Section comparisons, layout evidence, code checks, alignment and optional previews can read parts of a file again. The reader checks the open file's length and, when available, modification time against the initial values. A detected change or read failure returns an error. There is no atomic snapshot across files. A concurrent change that preserves those values can evade the check. Compare stable files.

## Section layouts

[Layout parsing](../src/layout.rs) uses the low-level Mach-O reader in `object`. It consumes the declared load commands, validates file-backed section bounds and rejects overlaps or ambiguous names. Header and load commands, inter-section gaps and trailing data complete the partition. A gap may contain non-padding data. Trailing bytes can include symbols or relocations. The parser does not validate those structures. Empty and zero-fill sections contribute no file bytes.

Mach-O section matching uses the exact segment and section names. Names must be printable ASCII without spaces or commas. The limits are 4,096 commands and 256 declared sections per file. On failure the affected input becomes one raw region. If either layout is unavailable or the two formats differ, the paired section table is empty. File-level ranges still label each available side.

[The ELF reader](../src/layout/elf.rs) uses `object` to read little-endian ELF64 file, program and section headers. Headers occupy their own regions. Nonempty file-backed sections match by exact name. Null sections and `SHT_NOBITS` have no file bytes. The reader rejects overlaps, missing section tables and ambiguous names. Limits are 512 section headers, 4,096 program headers and 256 bytes per name. Names must be printable ASCII without spaces, commas or path separators. An ELF segment can overlap many sections and is never added to the file partition a second time.

## Linker fields

[Linker analysis](../src/linker.rs) compares identifiers and signature payloads from two inputs of the same supported format. It works in normal comparisons and verification without invoking a compiler, linker or signature tool.

**Mach-O** uses the validated load command sequence. A 24-byte `LC_UUID` stores its 16-byte payload after the command header. A 16-byte `LC_CODE_SIGNATURE` gives the file offset and size of a separate blob. An empty, out-of-bounds or overlapping signature interval produces a warning. The comparison reads the blob as opaque data. It makes no claim about validity, identity of a signer or signature format.

**ELF** uses [note records](../src/layout/notes.rs) in `SHT_NOTE` sections and `PT_NOTE` segments. The owner must be exactly `GNU` followed by NUL, the type must be `NT_GNU_BUILD_ID` and the descriptor must have 1–256 bytes. The reader uses the record alignment to locate the descriptor. A matching section name alone has no effect. A descriptor found at the same file interval through both tables counts once. Separate candidates are ambiguous even if their bytes match.

The note scans share a budget of 1 MiB and 4,096 records per file, including repeated visits through both tables. A malformed record, unsupported alignment, conflicting region or exceeded limit makes the ID unavailable and leaves the byte comparison intact. For a linked ELF file with a program table and no section table, the reader can still use `PT_NOTE`. It warns that section analysis is unavailable. It never substitutes an executable segment for an executable section.

For each field the reader compares the actual payloads in blocks, even when their start positions differ. SHA-256 fingerprints allow independent checks without disclosing the payload. Only matching file intervals contribute to `at_offsets` and `first_mismatch`. A missing, moved, resized or ambiguous field leaves its positions in `other_bytes`. The first mismatch can be located even when the detailed range was omitted.

```text
different_bytes = identifier.at_offsets + signature.at_offsets + other_bytes
```

Treat an absent signature as zero in this equation. This is a separate breakdown of the same positions counted by [layout attribution](#accounting-for-section-movement). For example, Mach-O load commands lie outside sections, so the layout view includes a UUID change in `unresolved` while the linker view locates it precisely. Neither calculation changes the verdict or a code check.

## Two coordinate systems

[The scan](../src/diff.rs) compares equal file offsets and splits mismatching runs at every boundary in either file, including EOF. An unmatched tail counts once. A common prefix and a matching shifted suffix can also identify a possible single insertion or deletion. Repeated bytes can admit multiple alignments. The algorithm uses the longest common prefix.

A second comparison starts at each matched section's own offset. Identical contents at different offsets count as a move. This can produce many positional differences and zero section-relative differences. Never add the two counts. No bytes are stripped or normalised.

The positional scan takes linear time. The first 256 runs are retained unless a later run is strictly larger than every previous run, in which case it replaces the last retained run. Ties prefer the earliest largest run.

## Finding shifted matches

[Alignment](../src/alignment.rs) starts with the common prefix and a non-overlapping common suffix. When the lengths differ, it checks the suffix from the ends of both files in blocks. A lone insertion or deletion is reported in `single_edit`. Otherwise the search works inwards from the start of the remaining interval.

1. When each remaining side is at most 256 bytes long, a longest common subsequence gives exact byte matches. Ties skip the left byte first.
2. For a larger interval, search for identical 16-byte anchors starting up to 16 KiB ahead on each side. Use full byte strings as keys. Pick the smallest combined skip, then the earliest left offset. Extend the match by direct comparison across block boundaries.
3. Classify intervening data as an insertion, deletion or replacement. Stop at 64 edits or when no anchor is available. Keep the unresolved interior and any verified suffix in the result.

The segments cover both files in order. Each equal segment contains byte-identical data. A complete alignment can still be ambiguous or use more edits than another valid alignment. To reduce noise, complete results appear only when a match shifts, and equal-size files need at least two matched bytes at shifted offsets. Partial results always include a warning. Alignment never changes the raw count, executable-section checks, finding status or exit code.

## Verifying a rebuild

[The verifier](../src/verify.rs) compares two pairs in the same order. Before A and after A must refer to the same side of the experiment, and likewise for B.

```rust
use bytewhy::{Options, verify_bytes};
let report = verify_bytes([b"abc", b"axc"], [b"abc", b"abc"], Options::default());
assert_eq!(report.verification.as_ref().unwrap().cleared.bytes, 1);
assert!(report.comparisons[1].identical);
```

The scan compares the ordered pair of bytes at each position before and after rebuilding. EOF is a distinct value. Matching positions in both pairs are ignored. History uses all input bytes, including mismatches omitted from the retained lists. Two identities hold even when both lengths change.

```text
before.different_bytes = cleared.bytes + persisted.bytes + changed.bytes
after.different_bytes  = introduced.bytes + persisted.bytes + changed.bytes
```

`persisted` requires the entire ordered pair to match its previous values. `changed` means a mismatch continued at the same offset with different values. These are positional observations. They cannot identify corresponding instructions after a section moves.

The code check compares executable sections by name and content between successive builds of each side. It uses `SHF_EXECINSTR` for ELF, and `__TEXT,__text` or either instruction attribute for Mach-O. An intact move is harmless to this check. A section added to or removed from the executable set counts as a change. No comparable layouts or an empty union gives `unavailable`. Matching section bytes cannot prove equivalent program behaviour.

Calling `Verification::require_unchanged_code` records an optional check. It passes only with two unchanged results. A detected change takes priority over a missing result. Otherwise a missing code comparison gives `unavailable`. The CLI flag `--require-unchanged-code` combines this check with the after-pair verdict. Failure of either condition exits 1. The original comparisons and mismatch history stay the same.

## Following a reference

[The DWARF reader](../src/dwarf.rs) uses `gimli` to walk compilation units and their abbreviation tables in little-endian Mach-O and ELF64 inputs. It records the file interval consumed by each string field. Direct `DW_FORM_strp` and `DW_FORM_line_strp` offsets resolve into the corresponding string section. Inline `DW_FORM_string` values live in the field itself. Resolved strings are compared as bytes and never copied into the report.

The reader pairs compilation units in file order and requires equal unit counts. It pairs root attributes by name within each unit. These include the directory (`DW_AT_comp_dir`), compilation unit name (`DW_AT_name`) and compiler description (`DW_AT_producer`). This is a positional pairing heuristic. Reordered units can give misleading matches. For direct references, both fields must also share their offset within `__debug_info`, tag, attribute name, width and target section.

[The ELF relocation reader](../src/dwarf/elf.rs) handles direct offsets and selected explicit addends in relocatable objects. For `.debug_info`, it checks section links, symbol indices, field bounds and overlapping records. Supported relocations are x86-64 `R_X86_64_32` and `R_X86_64_64`, and AArch64 `R_AARCH64_ABS32` and `R_AARCH64_ABS64`. For a string or abbreviation reference it requires a matching field width and a zero-valued section symbol targeting the expected table. The addend then supplies the section offset. This preserves the original zero placeholder and the separate file offset of the addend. The reader leaves the input untouched. Compressed DWARF and implicit REL records are outside this reader's scope.

[The Apple lookup table reader](../src/dwarf/apple.rs) follows HASH v1 key chains in `__apple_names`, `__apple_namespac`, `__apple_types` and `__apple_objc`. It accepts ordered contiguous chains and fixed-width data atoms of 1, 2, 4 or 8 bytes. It resolves only the keys as string offsets, skipping the associated records. Key counts and section-relative field positions must match across the pair.

A shifted reference has a different target offset and the same string bytes. To link it to a directory change, bytewhy first checks whether replacing just one compilation directory reproduces the **entire** second `__debug_str` or `.debug_str` table. The prefix and suffix, including the terminator, must match. A linked reference must point past that directory in both tables and move by exactly the table size change. This test says nothing about bytes outside those fields or the two strings being compared.

### Bounds and partial results

- Per input, the reader accepts up to 16 MiB of debug info, 1 MiB of abbreviations, 1,024 units, 64 distinct abbreviation table offsets and a combined budget of one million entries and attributes. It allows 65,536 string fields, 65,536 debug info relocations and 16 KiB per resolved string.
- Each Apple table allows 65,536 buckets, hashes and keys apiece, and up to 32 atom descriptors. The report retains up to 48 paired unit attributes and four shifted references per section.
- Indexed, indirect and supplementary string forms, conflicting relocations, unsupported layouts and exhausted budgets can prevent field analysis. Check `dwarf.warnings` for partial results. Independent tables and the original byte scan remain available when a reader fails.

## Evidence and presentation

For an ordinary pair, a changed compilation directory, producer or unit name can support a hypothesis. The finding describes possible inputs and a verification step. A matching code section alone cannot establish reproducibility.

[The demo](../src/experiment.rs) is the only build entry point. It uses a compiled-in fixture, checks the installed rustc release and commit, records the host and selects a target from a fixed list, and runs five sequential compiler invocations. Each artifact is captured once. The default object experiment uses the same snapshots for the three build comparisons and the additional comparison of Alpha before and after mapping.

The [linked experiment](../src/experiment/linked.rs) instead passes an absolute source filename to rustc and uses `file!()` in a fixed-size byte array. Both builds use the same link driver, output basename, compiler settings and environment cleared except for a fixed system PATH. The original mapping keeps the last root component. The second replaces it with an equal-length common name. The final build changes only the tab width. No compiled fixture is run.

The path finding requires a unique complete expected filename per input in a shared data section at matching offsets, the common mapped filename in both rebuilt files and a byte-identical rebuilt pair. It counts differing positions in that filename. The linker fields are measured separately. Any unmatched positions outside those fields remain unexplained. The experiment records the driver version, without claiming to pin native SDKs or identify the linker's internal algorithm.

Path evidence requires `DW_AT_comp_dir` to resolve to both complete build roots at matching file intervals. The original ranges must be complete and overlap the roots. Both rebuilt objects must resolve the field to `/build` and match byte for byte. Only the overlap is attributed. If the evidence is incomplete, the original differences stay unexplained.

### Counting fixed offsets in the demo

The demo compares Alpha with itself before and after path mapping. The original `experiment.mapping_attribution` breakdown requires a confirmed original root change and the exact string-table replacement described above. The responsible field must resolve to the full original and mapped directory intervals measured by the demo.

- When both tables begin at the same file offset, subtract their length difference from the section-relative mismatch count. This leaves exactly the mismatches in their shared extent.
- Count a linked reference's changed bytes only when its encoded field occupies the same interval in both files. For an explicit ELF relocation the addend interval takes the place of the field.
- `unexplained_bytes` counts everything left after those two checks. This preserves the meaning of the field introduced in 0.5. For the full breakdown, read `experiment.mapping_effect.attribution` separately. Adding the two breakdowns would double count positions.

### Accounting for section movement

[Layout attribution](../src/attribution.rs) uses the original, unmodified bytes. It runs on differing comparisons with a section table, including the two pairs in verification. It does not require a controlled rebuild. The resulting counts describe the relationship between bytes. Only independent build evidence can confirm a cause.

For each matched section that changed or moved, record the difference in starting offsets and sizes, B minus A. When the same file-backed section immediately precedes it in both layouts, the following identity shows how the shift propagated.

```text
start shift = preceding section's end shift + change in intervening gap
```

If the preceding sections differ or either one is absent, both `follows` and `gap_change` are null. A gap can include arbitrary data. For example, the [ELF sample](../examples/linux-x86_64/report.json) shows a 68-byte earlier end for `.comment` and a four-byte increase in the gap before `.eh_frame`. Its start shifted by −64 bytes.

Only a mismatch at a file offset `p` inside both intervals of the **same named section** can receive evidence from that section. Let `d` be the start shift. For a move, both `A[p]` and `B[p]` must have counterparts at the same section-relative coordinates in the other file.

```text
A[p] ≠ B[p]       original positional mismatch
A[p] = B[p + d]   first check
B[p] = A[p - d]   second check
```

| Category | Evidence for one differing position |
| --- | --- |
| `string_table` | Same start. Replacing the compilation directory reproduces the entire debug string table. |
| `reference` | Same start. Both bytes belong to the same position in a linked offset encoding. |
| `content` | Same start. The bytes differ without either of the field checks above. The cause remains unknown. |
| `intact_move` | The entire section moved with identical contents. Both checks follow from the section comparison. |
| `shifted_match` | The section moved and changed. Both checks pass for this position. |
| `moved_reference` | Both counterparts exist. At least one check fails, and every failed check compares corresponding bytes of a verified linked offset encoding. |
| `unresolved` | A counterpart is absent, a failed check lacks a linked encoding, or the position lies outside all same-section overlaps. |

The classifier keeps all verified encoding intervals until counting finishes, independently of the public DWARF sample limit. A physical ELF RELA addend supplies the interval when present. An integer with the expected delta alone is insufficient. If both checks touch updated references, the position still counts once.

The raw scan separately counts positions past EOF, in neither section, in a section on only one side or in different sections. Their sum must agree with the remainder after subtracting all row counts from the raw total. These positions form `outside_overlap`, a subset of `unresolved`. A moved section with disjoint intervals can have zero classified positions and still appear in the placement view.

These checks use up to four reusable 256 KiB read buffers and one sample per nonempty category per section. They cover omitted ranges and are independent of the bounded alignment search. The [fixture check](../scripts/check_rebuild.py) recounts the differences directly from the artifacts. [Generated cases](../tests/cascade.rs) also exercise edits, reordering, resizing and missing counterparts.

### Report interaction and CI

[The renderers](../src/render.rs) use one serialisable report. The HTML embeds escaped JSON, assigns file-derived text through DOM text nodes, and loads no external resources. Reports contain no timing data or generation timestamps.

[Investigation controls](../src/report/investigation.js) operate on retained data. The hex cursor indexes a maximum of 16 disclosed bytes per range and side. Zoom changes the visible interval on both tracks. File headers count as metadata. Gaps and trailing data fall under other bytes. A category filter includes a range if either side matches. File-offset counts and section-relative counts keep their original meaning.

The fragment forms are `#BUILD/finding`, `#BUILD/range/START`, `#BUILD/field/INDEX`, `#BUILD/linker/INDEX`, `#BUILD/layout/INDEX` and `#BUILD/aligned/INDEX`. START is an absolute decimal file offset. Indices are zero-based positions in the report's menus or field buttons. Use fragments with the exact same report. The reader validates the build, view and number before selecting a destination. Invalid links fall back to the default view.

The [layout panel](../src/report/layout.js) links a sample to its retained range when available. Otherwise it can mark the single sampled position in both files. This overlay has no hex preview or range link and leaves the retained list and its counts intact.

The [Markdown renderer](../src/render/markdown.rs) uses predefined labels, counts, offsets and known DWARF attribute names. Paths, section names, arbitrary explanations, digests and byte values are excluded. The CLI writes to stdout and never opens a CI service or summary file. The caller chooses the destination.

## JSON v1

See the linked [Mach-O](../examples/macos-arm64/linked/report.json) and [ELF](../examples/linux-x86_64/linked/report.json) examples, [object demo](../examples/macos-arm64/report.json) and [verification](../examples/linux-x86_64/verify.json). Consumers should check `schema_version`, tolerate additional fields and use structured data instead of parsing the explanation text.

| Field | Meaning |
| --- | --- |
| `tool_version` | Version of bytewhy that produced the report. Added in 0.2.0. |
| `comparisons[].id` | `pair` for a local comparison, `before` and `after` for verification, or `original`, `mapped`, `control` in demo order |
| `left`, `right` | Size in bytes, lowercase SHA-256, format and nullable warning. Path is opt-in. |
| `identical`, `different_bytes` | Whole-file verdict and exact positional count |
| `linker` | Optional since 0.7.0. Same-format linked images or recognised linker fields. Contains `identifier`, optional `signature`, `other_bytes` and `code_status` of `unchanged`, `changed` or `unavailable` for executable sections across this pair. |
| `linker.identifier`, `linker.signature` | `kind` is `LC_UUID`, `GNU build ID` or `LC_CODE_SIGNATURE`. Payload `status` is `equal`, `changed`, `left_only`, `right_only`, `absent` or `unavailable`. Check `warnings` before interpreting a missing location. |
| Linker field locations and counts | Nullable `left` and `right` contain `source`, `span` and payload `sha256`. `at_offsets` counts mismatches inside a shared, identical interval. `first_mismatch` is the first such absolute offset or null. |
| `range_count`, `range_limit`, `omitted_ranges` | Total boundary-split runs, retention limit and excluded runs |
| `ranges[]` | Each side is null past EOF or has `start`, `end`, `region` and an optional `preview` limited by `hex_byte_limit`. |
| `sections[]` | Section name, nullable left and right bounds, status, relative mismatch count and nullable relative `first_change`. Status is `unchanged`, `moved`, `changed`, `moved_and_changed`, `added` or `removed`. |
| `sections[].kind` | Added in 0.5.0. `code` takes precedence if either side is executable. `debug`, `metadata` and `other` use section-name conventions for display. |
| `attribution` | Optional since 0.6.0. Omitted for identical inputs and comparisons with an empty section table. See [section movement](#accounting-for-section-movement). |
| `attribution.totals` | Seven mutually exclusive counts. Their sum equals `different_bytes`, including mismatches in omitted ranges. |
| `attribution.outside_overlap`, `attribution.outside` | Subset of `totals.unresolved` and its breakdown into `eof`, `non_section`, `section_edge` and `cross_section`. EOF takes precedence. |
| `attribution.sections[]` | Matched changed or moved sections in A file order. Each row has `name`, `shift`, `size_change`, nullable `follows` and `gap_change`, nullable `overlap` and the same seven `counts` within that overlap. |
| `attribution.sections[].samples[]` | First mismatching file `offset` per nonempty `kind`. Optional `encodings[]` contains `left` and `right` file intervals and `storage` of `field` or `rela_addend`. |
| `single_edit` | Null or an insertion or deletion with offset and length, transforming left to right |
| `alignment` | Optional since 0.4.0. A bounded alignment independent of the positional ranges. `complete` is false when an unresolved span remains. `warning` is null for a complete result. |
| `alignment.segments[]` | `kind` is `equal`, `insertion`, `deletion`, `replacement` or `unresolved`. Both `left` and `right` have `start` and `end`. An insertion has an empty left interval and a deletion has an empty right interval. |
| `alignment.matched_bytes`, `alignment.shifted_bytes` | Total length of equal segments, and the subset where the two starting offsets differ. Each match counts once. |
| `alignment.edit_count` | Number of insertions, deletions and replacements in this alignment. Search parameters are `edit_limit`, `anchor_bytes` and `lookahead_bytes`. |
| `finding` | Status of `observation`, `hypothesis`, `confirmed` or `unexplained`, and a human-readable explanation. A DWARF hypothesis can include `subject`, `alternative` and `verification`. |
| `dwarf` | Optional per comparison. Unit count, paired attributes, reference groups, nullable `text_identical`, count of intact moves and warnings. `text_identical` covers `__TEXT,__text` on Mach-O and executable section bytes on ELF. |
| `dwarf.attributes[]` | One-based unit, field name, whether its string changed and a location per side. Each location includes the encoded `field`, resolved `string` excluding NUL, target `section` and section-relative string `offset` and optional `relocation` interval for an explicit ELF addend. |
| `dwarf.references[]` | Per section, `compared` pairs, `changed_targets`, `shifted` references, `shifted_bytes` within the encoded offsets (including ELF addends), `linked` shifts and bounded `samples`. |
| `dwarf.table_delta`, `dwarf.table_unit` | Signed right minus left table length and the unit whose directory accounts for the table change. Both are null without a match. Zero means the replacement preserves length. |
| `dwarf.linked_references` | Sum of `linked` across all groups. Counts fields, including multiple references to one string. |
| `dwarf.references[].linked_file_bytes` | Changed bytes in linked offset encodings at matching file intervals. `samples[].linked` records whether that particular shift matched the directory replacement. |
| `verification.code_gate` | Present only when requested. `passed`, `changed` or `unavailable` describes the executable-section check independently of the after-pair verdict. |
| `verification.outcome` | `identical` when both pairs match internally, `resolved` when only the after pair matches, `regressed` when only the before pair matches, or `still_different` when both differ. |
| `verification.cleared`, `persisted`, `changed`, `introduced` | Each has exact `bytes` and `range_count`, the first `verification.range_limit` contiguous `ranges` (64) and `omitted_ranges`. |
| `verification.left_code`, `right_code` | `status`, `sections_checked` and `changes` for each side of the rebuild. Each change uses the section diff format with `left` for before and `right` for after. |
| `linked_experiment` | Linked demo only, added in 0.7.0. Compiler, driver, target, shared flags, original and replacement mappings, source digests and control. `original_path` and `mapped_path` are nullable intervals. `root_bytes` counts differing path positions. `unexplained_bytes` counts positions outside comparable linker fields and confirmed path evidence. |
| `experiment` | Object demo only. Compiler, target, shared flags, mapping, source hashes, change, full-string match intervals, observed root overlap and unexplained original byte count. |
| `experiment.mapping_effect` | Additional comparison with ID `impact`. Keeps the three existing `comparisons` in their original order. |
| `experiment.mapping_attribution` | The original fixed-offset breakdown. `string_table_bytes`, `reference_bytes` and `unexplained_bytes` sum to `mapping_effect.different_bytes` before considering section movement. |

All intervals are half-open. Add `first_change` to each present section's start to locate the first relative difference. If that sum equals the end of the shorter section, its contents ended there.
