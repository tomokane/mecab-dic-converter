# git-deps Notes

This directory keeps the dependency-porting artifacts that were used while moving local dependency patches out of `vendor/` and into forked repositories.

Current state:

- `mecab-dic-converter` depends on git-pinned forks, not on `vendor/`.
- The live dependency wiring is in `Cargo.toml` and `Cargo.lock`.
- The local `vendor/` directory has been removed.

Historical note:

- The `.patch` files in this directory intentionally preserve the original diff headers from the earlier vendor-based workflow.
- Because of that, they still contain paths such as `vendor/vibrato-rkyv/...` and `vendor/crawdad-rkyv/...`.
- Those paths are archival context only and are not used by the current build.

The main migration narrative is documented in `port-map-vibrato-rkyv-v0.7.7.md`.