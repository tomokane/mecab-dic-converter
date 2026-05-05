# Third-Party Notes

This repository's own source code is licensed under `MIT OR Apache-2.0`.

That license does not automatically apply to external dictionaries, external corpora,
generated dictionary artifacts, or upstream patch material.

## Important boundaries

- This repository does not currently ship `mecab-0.996/`, `mecab-dicts/`, or other local validation assets mentioned in the README
- If you use this tool with external dictionaries, you must verify the license of the input dictionary and any output artifact you redistribute
- Generated outputs such as reconstructed CSV files or compiled downstream dictionaries can still inherit restrictions from the source dictionary data

## Referenced upstream projects

- MeCab: the upstream project states that MeCab itself is available under GPL, LGPL, or BSD terms
- vibrato-rkyv: the fork used by this repository declares `MIT OR Apache-2.0`
- crawdad-rkyv: the fork used by the feature-enabled dependency graph declares `MIT OR Apache-2.0`
- Lindera and `lindera-dictionary`: MIT

## Patch artifacts under `patches/git-deps/`

Files in `patches/git-deps/` are archival patch materials derived from upstream projects and migration work.

- Treat those files as containing third-party material under the licenses of the upstream projects they modify
- Keep existing copyright and license notices when redistributing those patch files
- Do not assume those files are covered only by this repository's top-level code license

## UniDic caution

UniDic licensing is not uniform across all variants.

- The NINJAL commercial-use page states that `Ver.2.x` and later modern written UniDic and `Ver.2.2.x` and later modern spoken UniDic are available under GPL v2.0 / LGPL v2.1 / modified BSD triple-license terms
- The same page also states that other UniDic variants require prior consultation for commercial use
- The download page for historical and literary variants, including `近現代口語小説UniDic`, states that commercial use requires prior consultation and that published results must state that UniDic was used

If you plan to redistribute artifacts generated from a UniDic source, verify the exact variant and its current upstream terms before distribution.