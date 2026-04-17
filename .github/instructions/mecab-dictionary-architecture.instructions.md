---
description: "Use when implementing the Rust crate that parses compiled UTF-8 MeCab 0.996 dictionaries and converts them into Vibrato-compatible data. Covers zero-copy parsing with memmap2 plus zerocopy, decoder/resolver/encoder separation, dependency isolation, precise thiserror parse failures, and milestone-first development with a handcrafted mini binary."
name: "MeCab Dictionary Converter Architecture"
applyTo:
  - "src/**/*.rs"
  - "Cargo.toml"
---

# MeCab Dictionary Converter Architecture

- Target only compiled UTF-8 MeCab 0.996 dictionaries until the first milestone is complete. Do not add support for other encodings or dictionary versions yet.
- Default to zero-copy binary access. Use `memmap2` for file IO and use `zerocopy` as the primary tool for typed views over byte slices. Only introduce `bytemuck` when a concrete layout cannot be expressed cleanly with the existing `zerocopy` approach.
- Keep the pipeline split by responsibility.
  - `decoder` reads bytes and exposes raw IDs, offsets, numeric fields, and borrowed slices.
  - `resolver` reconstructs mappings such as IDs to part-of-speech names from decoder output.
  - `encoder` converts resolved data into forms accepted by Vibrato APIs.
- Create `resolver` as a top-level module from the beginning, even if it starts as a thin stub, so the architecture is explicit before the inference logic grows.
- Enforce dependency isolation.
  - `decoder` must not depend on `vibrato` or encoder-only types.
  - `resolver` may depend on decoder types, but not on `vibrato`.
  - `encoder` may depend on decoder and resolver outputs plus optional export crates.
- Model parse failures with `thiserror` and keep variants precise. Prefer dedicated errors such as `InvalidMagicNumber`, `UnexpectedEndOfFile`, `UnsupportedDictionaryVersion`, `InvalidAlignment`, `InvalidOffset`, `InvalidUtf8`, and `UnsupportedEncoding` instead of a catch-all parse error.
- Prefer borrowed views over eager allocation. If a copy is unavoidable, keep it at a boundary and state why the copy is required.
- The first milestone is not full dictionary conversion. Build a handcrafted mini binary with about 10 entries and prove that Rust can read it perfectly before adding broader format coverage or export logic.
- Keep tests aligned to module boundaries: binary layout tests near `decoder`, reconstruction tests near `resolver`, and output-shaping tests near `encoder`.