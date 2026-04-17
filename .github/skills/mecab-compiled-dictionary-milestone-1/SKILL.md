---
name: mecab-compiled-dictionary-milestone-1
description: 'Reverse engineer and implement milestone-1 parsing for compiled UTF-8 MeCab 0.996 dictionaries. Use when inspecting sys.dic, unk.dic, matrix.bin, char.bin, or dicrc; mapping mecab-0.996 C++ reader and writer code to Rust; validating binary offsets and invariants; or planning decoder/resolver/encoder work for Vibrato conversion.'
argument-hint: 'Describe the artifact, milestone slice, and whether you need source mapping, parser design, or validation.'
---

# MeCab Compiled Dictionary Milestone 1

## Goal

- Parse compiled UTF-8 MeCab 0.996 artifacts into borrowed Rust views that can later feed resolver and encoder stages.
- Keep milestone 1 scoped to `mecab-dicts/unidic-novel-v202512/`, starting with `sys.dic` and `unk.dic`.

## When to Use

- Reverse engineering compiled dictionary layout
- Comparing Rust parsing code with `mecab-0.996` C++ behavior
- Validating headers, offsets, alignment, and charset assumptions
- Planning the next implementation slice for decoder, resolver, or encoder

## Procedure

1. Confirm scope.
   - Treat `mecab-0.996/` as the legacy reference tree.
   - Treat `mecab-dicts/unidic-novel-v202512/` as the target artifact.
   - If the task does not require connection costs or character categories yet, keep `matrix.bin` and `char.bin` out of the critical path.
2. Read the references.
   - [MeCab 0.996 source map](./references/mecab-0.996-source-map.md)
   - [UniDic novel artifact notes](./references/unidic-novel-v202512.md)
   - [Milestone 1 checklist](./references/milestone-1-checklist.md)
3. Translate layout rules into Rust types.
   - Use `memmap2` for file IO.
   - Use `zerocopy` for fixed-layout headers and record views.
   - Keep the decoder free of `vibrato`.
4. Validate the target artifact before widening support.
   - Check magic, version, header size, charset, section spans, and end-of-file alignment.
   - If an artifact mismatch appears, return the mismatch as a finding instead of silently compensating for it.
5. Implement the smallest next slice.
   - File open and mmap
   - Header decode
   - Borrowed slices for double-array bytes, token records, and feature buffer
   - Tests or fixture coverage for the new invariant
6. Report the outcome.
   - Verified facts
   - Remaining unknowns
   - The next parser boundary to implement

## Guardrails

- Do not generalize beyond UTF-8 MeCab 0.996 until milestone 1 is complete.
- Do not hide binary-format uncertainty behind loose parsing.
- Do not let `matrix.bin` anomalies block `.dic` parsing unless the task explicitly requires matrix support.

## Deliverable Shape

- One narrow parser increment
- Explicit invariants and failures
- A clear next step toward resolver or encoder work
