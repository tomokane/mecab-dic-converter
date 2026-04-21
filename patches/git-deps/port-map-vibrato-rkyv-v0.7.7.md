# Port Map: `vibrato-rkyv v0.7.7` / `crawdad-rkyv v0.4.0-rkyv.2`

## Status

This port has already been completed in this repository.

- `mecab-dic-converter` now depends on git-pinned forks instead of `vendor/` or `[patch.crates-io]` overrides.
- The local `vendor/` directory has been removed.
- The `.patch` artifacts in this directory are kept as historical references, so their diff headers still mention the old `vendor/...` paths. That is intentional and does not reflect the current build configuration.

## Scope

This map describes how to port the current local patch set from:

- `vibrato-rkyv 0.6.13`
- `crawdad-rkyv 0.4.0-rkyv.2`

to:

- `vibrato-rkyv 0.7.7`
- `crawdad-rkyv 0.4.0-rkyv.2`

The source patches are:

- `patches/git-deps/vibrato-rkyv-0.6.13.patch`
- `patches/git-deps/crawdad-rkyv-0.4.0-rkyv.2.patch`

## What Must Survive The Port

This repository currently depends on the following patched APIs:

- `SystemDictionaryBuildStage`
- `SystemDictionaryBuildProgressUnit`
- `SystemDictionaryBuildProgress`
- `SystemDictionaryBuilder::from_readers_with_progress(...)`
- `SystemDictionaryBuilder::from_readers_with_matrix_costs(...)`
- `SystemDictionaryBuilder::from_readers_with_matrix_costs_and_progress(...)`
- `TrieBuildProgress`
- `Trie::from_records_with_progress(...)`

If these APIs are not recreated on the target forks, this repository will not compile.

The immediate local call sites are in `src/encoder/vibrato_rkyv.rs`.

## High-Level Findings

- `vibrato-rkyv 0.7.7` is now a workspace root. The library crate lives under `vibrato/`.
- The old `0.6.13` patch targeted files under root `src/`. In `0.7.7`, the equivalent files are under `vibrato/src/`.
- `crawdad-rkyv 0.4.0-rkyv.2` still uses the same single-crate `src/` layout, so the crawdad patch is almost a direct carry-over.
- `v0.7.x` changed dictionary loading and caching APIs such as `Dictionary::from_path(path, mode)` and `Dictionary::from_zstd(path, strategy)`, but this repository does not depend on those loader changes for its encoder path.
- `DictionaryInner::write(...)` still exists in `vibrato-rkyv 0.7.7`.
- `SystemDictionaryBuilder::from_readers(...)` still exists in `vibrato-rkyv 0.7.7` with the same role.
- `MatrixConnector::new(data, num_right, num_left)` still exists in `vibrato-rkyv 0.7.7`, so the matrix-cost fast path can still be implemented.
- `MODEL_MAGIC` is still `"VibratoTokenizerRkyv 0.6\n"`, so the on-disk model format name did not jump to `0.7`.

## File Move Map

### `vibrato-rkyv`

| Current patch target (`0.6.13`) | `0.7.7` target | Port status | Notes |
| --- | --- | --- | --- |
| `src/dictionary/builder.rs` | `vibrato/src/dictionary/builder.rs` | Required | Main patch body: progress enums, progress-aware builders, matrix-cost fast path |
| `src/dictionary/lexicon.rs` | `vibrato/src/dictionary/lexicon.rs` | Required | Lexicon parse/build progress glue |
| `src/dictionary/lexicon/map.rs` | `vibrato/src/dictionary/lexicon/map.rs` | Required | WordMap progress and trie bridge |
| `src/dictionary/lexicon/map/trie.rs` | `vibrato/src/dictionary/lexicon/map/trie.rs` | Required | Bridge to `crawdad_rkyv::Trie::from_records_with_progress(...)` |
| `src/dictionary.rs` | `vibrato/src/dictionary.rs` | Required | Re-export progress types from `dictionary::builder` |
| `src/lib.rs` | `vibrato/src/lib.rs` | Required | Crate-root re-export wiring |

### `crawdad-rkyv`

| Current patch target | Target | Port status | Notes |
| --- | --- | --- | --- |
| `src/builder.rs` | `src/builder.rs` | Required | Add `TrieProgressReporter`, `build_from_records_with_progress(...)`, recursive progress wiring |
| `src/trie.rs` | `src/trie.rs` | Required | Add `TrieBuildProgress` and `Trie::from_records_with_progress(...)` |
| `src/lib.rs` | `src/lib.rs` | Required | Re-export `TrieBuildProgress` |

## Hunk Map

### `vibrato/src/dictionary/builder.rs`

Port these hunk groups from the `0.6.13` patch:

1. Add public progress types.
   - `SystemDictionaryBuildStage`
   - `SystemDictionaryBuildProgressUnit`
   - `SystemDictionaryBuildProgress`

2. Split the existing `build(...)` implementation into:
   - `build(...)` delegating to a no-op progress callback
   - `build_with_progress(...)`

3. Extend the normal text-input path.
   - Keep `from_readers(...)` as the compatibility wrapper
   - Add `from_readers_with_progress(...)`

4. Add the dense-matrix fast path used by this repository.
   - `from_readers_with_matrix_costs(...)`
   - `from_readers_with_matrix_costs_and_progress(...)`
   - `matrix_connector_from_costs(...)`

5. Add `emit_build_progress(...)` helper.

6. Carry the test for matrix length mismatch.

Porting notes:

- This is the single most important file for the local crate.
- The local encoder now builds directly from `MatrixView` costs instead of streaming `matrix.def` text, so the `from_readers_with_matrix_costs*` methods are not optional.
- `0.7.7` still contains `MatrixConnector::from_reader(...)` and `MatrixConnector::new(...)`, so the helper shape is still valid.
- `0.7.7` still has `from_readers_with_bigram_info(...)`; do not regress it while adding the new methods.

### `vibrato/src/dictionary/lexicon.rs`

Port these hunk groups:

1. Add:
   - `LexiconBuildPhase`
   - `LexiconBuildProgressUnit`
   - `LexiconBuildProgress`

2. Add `from_entries_with_progress(...)`.

3. Make `from_entries(...)` delegate to `from_entries_with_progress(...)` with a no-op callback.

4. Add `parse_csv_with_progress(...)`.

5. Make `parse_csv(...)` delegate to the progress-aware version.

6. Add helpers:
   - `emit_lexicon_progress(...)`
   - `progress_report_interval(...)`

Porting notes:

- The `0.7.7` file still has the same core `Lexicon { map, params, features, lex_type }` structure.
- This is a mostly direct port, but imports and line offsets will differ.

### `vibrato/src/dictionary/lexicon/map.rs`

Port these hunk groups:

1. Add:
   - `WordMapBuildPhase`
   - `WordMapBuildProgress`
   - `MIN_PROGRESS_UPDATE_STEP`

2. Add `WordMap::new_with_progress(...)`.

3. Make `WordMap::new(...)` delegate to the progress-aware variant.

4. Replace `WordMapBuilder::build(...)` with `build_with_progress(...)`.

5. Use `Trie::from_records_with_progress(...)` for the trie phase.

6. Add helpers:
   - `exact_progress_total(...)`
   - `progress_report_interval(...)`

Porting notes:

- `0.7.7` still uses the same `WordMap` / `WordMapBuilder` layout.
- This file is the glue between lexicon-level progress and crawdad-level trie progress.

### `vibrato/src/dictionary/lexicon/map/trie.rs`

Port these hunk groups:

1. Add `use crawdad_rkyv::TrieBuildProgress;`
2. Add `Trie::from_records_with_progress(...)`

Porting notes:

- This is a small adapter patch.
- It will not compile until the crawdad fork exposes `TrieBuildProgress` and `from_records_with_progress(...)`.

### `vibrato/src/dictionary.rs`

Port this hunk group:

1. Expand the existing re-export from:
   - `SystemDictionaryBuilder`
   to:
   - `SystemDictionaryBuildProgress`
   - `SystemDictionaryBuildProgressUnit`
   - `SystemDictionaryBuildStage`
   - `SystemDictionaryBuilder`

Porting notes:

- `0.7.7` already contains more loader and caching surface than `0.6.13`.
- Preserve all existing `CacheStrategy`, `LoadMode`, legacy, and cache-related code.
- Do not reapply the old cleanup-only hunk that changed `let mut dict_file` to `let dict_file`; that was incidental and is not part of the port goal.

### `vibrato/src/lib.rs`

Port this hunk group:

1. Expand the crate-root re-export so that it still exports:
   - `Dictionary`
   - `LoadMode`
   - `CacheStrategy`
   - `SystemDictionaryBuilder`
   - `SystemDictionaryBuildProgress`
   - `SystemDictionaryBuildProgressUnit`
   - `SystemDictionaryBuildStage`

Porting notes:

- `0.7.7` already exports `CacheStrategy`, so the patch must merge with the newer export line instead of replacing it with the `0.6.x` one.

### `crawdad-rkyv/src/trie.rs`

Port these hunk groups:

1. Add `TrieBuildProgress`
2. Add `Trie::from_records_with_progress(...)`

Porting notes:

- Upstream `crawdad-rkyv 0.4.0-rkyv.2` still does not expose these APIs.
- The `Trie` layout is otherwise unchanged enough for a direct port.

### `crawdad-rkyv/src/lib.rs`

Port this hunk group:

1. Expand `pub use trie::Trie;` to `pub use trie::{Trie, TrieBuildProgress};`

### `crawdad-rkyv/src/builder.rs`

Port these hunk groups:

1. Add `use crate::trie::TrieBuildProgress;`
2. Add `MIN_PROGRESS_UPDATE_STEP`
3. Add `TrieProgressReporter`
4. Change `build_from_records(...)` into a delegating wrapper
5. Add `build_from_records_with_progress(...)`
6. Rename the recursive worker from `arrange_nodes(...)` to `arrange_nodes_with_progress(...)`
7. Add `progress_report_interval(...)`

Porting notes:

- This is still a direct port target because the crate layout and builder structure remain effectively the same.
- The recursion shape in upstream still matches the original patch assumptions.

## New `0.7.7` Realities To Preserve While Porting

These are real upstream changes and should not be overwritten by an old patch application:

- `vibrato-rkyv` is a workspace root with members:
  - `vibrato`
  - `compiler`
  - `map`
  - `tokenize`
  - `evaluate`
  - `examples/*`

- The library crate package is now defined in `vibrato/Cargo.toml`.
- The upstream compiler package is now defined in `compiler/Cargo.toml`.
- Loader APIs introduced in `0.7.x` such as `LoadMode` and `CacheStrategy` are already part of upstream and should remain untouched unless you deliberately want to patch loader behavior too.

## Current Repository State

The migration described above has already been applied in this repository.

### `Cargo.toml`

The current dependency line is:

- `vibrato-rkyv = { git = "https://github.com/tomokane/vibrato-rkyv.git", rev = "f577aada96ec7f0f8f36f4c98c6e4bc680167e99", optional = true, default-features = false }`

`Cargo.lock` pins the same git revision, and this repository no longer uses `vendor/` or `[patch.crates-io]` overrides.

The `crawdad-rkyv` fork is consumed transitively from the patched `vibrato-rkyv` fork.

This section remains here so the historical porting notes and the resulting final state are visible in one place.

## Suggested Port Order

1. Patch `tomokane/crawdad-rkyv` first.
2. Patch `tomokane/vibrato-rkyv` adapter file `vibrato/src/dictionary/lexicon/map/trie.rs`.
3. Patch `vibrato/src/dictionary/lexicon/map.rs`.
4. Patch `vibrato/src/dictionary/lexicon.rs`.
5. Patch `vibrato/src/dictionary/builder.rs`.
6. Patch `vibrato/src/dictionary.rs` and `vibrato/src/lib.rs` re-exports.
7. Update this repository's `Cargo.toml` to the `0.7` line and point it at the forks.
8. Run validation in both forks and in this repository.

## Validation Checklist

### In `tomokane/crawdad-rkyv`

Run from the fork root:

```bash
cargo test
```

### In `tomokane/vibrato-rkyv`

Run from the workspace root:

```bash
cargo test -p vibrato-rkyv
```

Optional additional validation for workspace integration:

```bash
cargo test -p compiler
```

### In this repository

After switching `Cargo.toml` to the patched forks:

```bash
cargo update -p vibrato-rkyv -p crawdad-rkyv
cargo test --features vibrato-export
cargo build --example build_system_dic_zst --features vibrato-export
```

## Non-Goals For This Port

These are not required to make the current local repository compile again:

- Porting upstream `compiler/` to expose progress in its own CLI
- Changing `Dictionary::from_path(...)` or `Dictionary::from_zstd(...)`
- Touching `tokenize/`, `map/`, `evaluate/`, or `examples/*` workspace members
- Reworking legacy dictionary conversion and cache behavior

## Fast Summary

- `crawdad-rkyv` is a near-direct reapply of the existing patch.
- `vibrato-rkyv` is not a direct reapply because the library moved under `vibrato/` and the crate root exports changed.
- The most important `0.7.7` port target is `vibrato/src/dictionary/builder.rs` because this repository now depends on the dense-matrix builder methods in addition to progress callbacks.
- Do not forget the local `Cargo.toml` version bump from `0.6.x` to `0.7.x`; without that, Cargo will not accept a `0.7.7` patched fork.