---
description: "Use when reverse engineering compiled MeCab 0.996 dictionary binaries, validating sys.dic/unk.dic/matrix.bin/char.bin layouts, or comparing Rust parsing code against mecab-0.996 and mecab-dicts/unidic-novel-v202512."
name: "MeCab Binary Analysis Workflow"
applyTo:
  - "src/**/*.rs"
  - "Cargo.toml"
---

# MeCab Binary Analysis Workflow

- Treat the checked-in `mecab-0.996/` tree as the source of truth for legacy C++ behavior. If a task mentions `0.966`, first confirm whether it actually means the checked-in `0.996` sources before widening scope.
- Treat the checked-in `mecab-dicts/unidic-novel-v202512/` artifact as the source of truth for target bytes. Prefer proving claims against the actual artifact over inferring from docs.
- Milestone 1 is dictionary parsing, not full conversion. Prioritize `sys.dic` first, then `unk.dic`. Keep `matrix.bin`, `char.bin`, and `dicrc` as supporting work unless the task explicitly depends on them.
- Start reverse engineering from these entry points:
  - `Dictionary::open()` in `mecab-0.996/src/dictionary.cpp`
  - `Dictionary::compile()` in `mecab-0.996/src/dictionary.cpp`
  - `Token` in `mecab-0.996/src/dictionary.h`
  - `Mmap<T>` in `mecab-0.996/src/mmap.h`
  - `Connector::open()` in `mecab-0.996/src/connector.cpp`
  - `CharProperty::open()` in `mecab-0.996/src/char_property.cpp`
  - `Param::load()` in `mecab-0.996/src/param.cpp`
- Prove every Rust binary layout against both the writer and the reader. Prefer this evidence chain: actual bytes -> MeCab writer/reader -> Rust layout type -> test or fixture.
- Preserve MeCab's size semantics. `Mmap<T>::size()` returns element count, while `file_size()` returns bytes. Do not mix those units when porting validation logic.
- For `.dic` files, validate at least these invariants before exposing parsed views:
  - `magic ^ 0xef718f77 == file_size_in_bytes`
  - `version == 102` for the checked-in `mecab-0.996` sources
  - the header is ten `u32` fields followed by a 32-byte charset string
  - token records are 16 bytes each in the checked-in `mecab-0.996` tree, and `tsize` should therefore be divisible by 16
  - `Dictionary::compile()` still pads the token buffer to an 8-byte boundary, even though that padding is a no-op for the current 16-byte `Token` layout
  - feature offsets are relative to the feature buffer, not to the file start
  - charset in both the header and `dicrc` is UTF-8 for milestone 1
- When the target artifact disagrees with MeCab's invariants, do not add speculative compatibility branches. Record the mismatch explicitly, narrow the current milestone, and leave the behavior unsupported until the format is explained.
- Parse errors should name the failed invariant or offset instead of returning a generic malformed-file error.
- Keep long reverse-engineering notes in skill references, not in Rust source comments.
