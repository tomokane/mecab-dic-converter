# Milestone 1 Checklist

## Scope freeze

- UTF-8 only
- MeCab 0.996 only
- Target directory: `mecab-dicts/unidic-novel-v202512/`
- `.dic` parsing before `matrix.bin` and `char.bin`

## Decoder done criteria

- Memory-map the file without copying payload sections
- Parse the fixed `.dic` header
- Validate magic, version, charset field, section spans, and end-of-file position
- Expose borrowed views for double-array bytes, token records, and feature buffer
- Use explicit parse error variants for each failed invariant

## Validation pass

- Add a handcrafted mini fixture for deterministic layout tests
- Spot-check the parsed header against the checked-in `sys.dic`
- Spot-check the parsed header against the checked-in `unk.dic`
- Add at least one negative test for each invariant the decoder enforces

## Not in milestone 1

- Full double-array lookup behavior
- Vibrato export
- Support for non-UTF-8 dictionaries
- Support for MeCab versions other than 0.996 / `DIC_VERSION = 102`
- Auto-recovery for inconsistent sidecar binaries
