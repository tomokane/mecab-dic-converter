# MeCab 0.996 Source Map

## Dictionary reader and writer

- `mecab-0.996/src/dictionary.cpp`
  - `Dictionary::open(const char *, const char *)`
    - opens the compiled dictionary with `Mmap<char>`
    - rejects files smaller than 100 bytes
    - reads ten `u32` header fields with `read_static`
    - validates `magic ^ 0xef718f77 == dmmap_->size()`
    - validates `version_ == DIC_VERSION`
    - treats the next 32 bytes as the charset string
    - advances through `dsize`, `tsize`, and `fsize` to expose double-array bytes, `Token` records, and the feature buffer
    - requires the final pointer to match `dmmap_->end()` exactly
  - `Dictionary::compile(...)`
    - builds the double-array trie value as `(token_offset << 8) | token_count`
    - serializes `Token` records contiguously
    - pads the token buffer to an 8-byte boundary by appending zeroed `Token` records
    - writes header, charset, double-array bytes, token buffer, and feature buffer in that order
    - backfills the first `u32` as `file_size ^ 0xef718f77`
- `mecab-0.996/src/dictionary.h`
  - `struct Token` is 16 bytes in the checked-in C++ layout:
    - `u16 lcAttr`
    - `u16 rcAttr`
    - `u16 posid`
    - `i16 wcost`
    - `u32 feature`
    - `u32 compound`
  - `token(const result_type &n)` uses `n.value >> 8` as the starting token index
  - `token_size(const result_type &n)` uses the low 8 bits as the token count
  - `feature(const Token &t)` interprets `t.feature` as an offset from the feature buffer start
  - `Dictionary::compile(...)` still runs an 8-byte alignment loop over the token buffer, but for this checked-in tree the 16-byte `Token` layout already satisfies that alignment

## Supporting binaries

- `mecab-0.996/src/connector.cpp`
  - `Connector::open(const char *, const char *)`
    - uses `Mmap<short>`
    - reads the first two `short` values as `lsize` and `rsize`
    - validates `lsize * rsize + 2 == cmmap_->size()`
    - treats the remaining `short` values as the cost matrix
- `mecab-0.996/src/char_property.cpp`
  - `CharProperty::open(const char *)`
    - reads the first `u32` as `csize`
    - validates `4 + 32 * csize + 4 * 0xffff == cmmap_->size()`
    - reads `csize` category names of 32 bytes each
    - interprets the remaining bytes as `CharInfo[0xffff]`
- `mecab-0.996/src/char_property.h`
  - `struct CharInfo` stores a 32-bit bitfield:
    - `type: 18`
    - `default_type: 8`
    - `length: 4`
    - `group: 1`
    - `invoke: 1`
- `mecab-0.996/src/param.cpp`
  - `Param::load(const char *)` reads `dicrc` as `key=value`
- `mecab-0.996/src/mmap.h`
  - `size()` returns element count, not bytes
  - `file_size()` returns raw byte length

## Constants and invariants

- `DictionaryMagicID` is `0xef718f77`
- `DIC_VERSION` is `102` in the checked-in `configure` and `configure.in`
- `.dic` header layout is:
  - `u32 magic`
  - `u32 version`
  - `u32 type`
  - `u32 lexsize`
  - `u32 lsize`
  - `u32 rsize`
  - `u32 dsize`
  - `u32 tsize`
  - `u32 fsize`
  - `u32 dummy`
  - `[u8; 32] charset`
  - `dsize` bytes of double-array data
  - `tsize` bytes of token data
  - `fsize` bytes of feature data
- In the checked-in tree, Darts units are 8 bytes and `Token` records are 16 bytes, so milestone-1 validation can safely require `dsize % 8 == 0` and `tsize % 16 == 0` for the current artifact family.
- There is no endianness marker in the format. The legacy implementation reads values with `memcpy` into native integers, so milestone 1 should assume little-endian host data.
- For milestone 1, the double-array section can stay opaque if the task is only to parse and validate section boundaries.

## Porting notes

- Treat the legacy C++ pointer arithmetic as behavior to preserve, not as API shape to copy directly.
- Validate offsets before casting borrowed slices into typed views.
- Keep matrix and char-property support separate from `.dic` parsing so artifact anomalies do not widen the initial parser surface.
