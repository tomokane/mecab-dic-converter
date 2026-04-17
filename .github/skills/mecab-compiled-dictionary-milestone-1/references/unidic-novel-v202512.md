# UniDic Novel Artifact Notes

## Files present in the checked-in artifact

- `README.md`
- `char.bin`
- `dicrc`
- `feature.def`
- `matrix.bin`
- `rewrite.def`
- `sys.dic`
- `unk.def`
- `unk.dic`

## Verified text configuration

- `dicrc` declares `dictionary-charset = utf8`
- `dicrc` declares `config-charset = utf8`
- `dicrc` declares `cost-factor = 700`

## Verified `sys.dic` header observation

- The first ten `u32` values from `sys.dic` are:
  - `magic = 4026757520` (`0xf0037190`)
  - `version = 102`
  - `type = 0`
  - `lexsize = 1929474`
  - `lsize = 39687`
  - `rsize = 35597`
  - `dsize = 33045896`
  - `tsize = 30871584`
  - `fsize = 463712503`
  - `dummy = 0`
- The 32-byte charset field begins with `UTF-8`.
- `magic ^ 0xef718f77 == 527630055`, which matches the observed `sys.dic` byte size.
- Section starts are `72` for the double-array payload, `33045968` for the token payload, and `63917552` for the feature payload.
- `tsize / 16 == lexsize`, so the checked-in `sys.dic` matches the 16-byte `Token` layout from `mecab-0.996/src/dictionary.h`.

## Verified `unk.dic` header observation

- The first ten `u32` values from `unk.dic` are:
  - `magic = 4017197504` (`0xef7199c0`)
  - `version = 102`
  - `type = 2`
  - `lexsize = 41`
  - `lsize = 39687`
  - `rsize = 35597`
  - `dsize = 3688`
  - `tsize = 656`
  - `fsize = 1399`
  - `dummy = 0`
- The 32-byte charset field begins with `UTF-8`.
- `magic ^ 0xef718f77 == 5815`, which matches the observed `unk.dic` byte size.
- Section starts are `72` for the double-array payload, `3760` for the token payload, and `4416` for the feature payload.
- `tsize / 16 == lexsize`, so the checked-in `unk.dic` also matches the 16-byte `Token` layout.

## Verified `char.bin` observation

- The first `u32` in `char.bin` is `11`, consistent with eleven category-name slots before the lookup table.

## Current anomaly to preserve, not smooth over

- The checked-in `matrix.bin` byte size is `2825476282`.
- Its first two observed 16-bit values are `0x079b` and `0x0d8b`.
- Those values do not reconcile with the `Connector::open()` size invariant from `mecab-0.996/src/connector.cpp`.
- They also do not match the `lsize` and `rsize` recorded in `sys.dic`.
- Treat `matrix.bin` parsing as a separate investigation. Do not let this anomaly block milestone-1 work on `sys.dic` and `unk.dic`.
