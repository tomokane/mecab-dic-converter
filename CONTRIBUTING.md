# Contributing

Issue や Pull Request は歓迎します。ただし、このリポジトリは compiled MeCab 辞書の解析と変換を主目的としているため、変更提案はそのスコープに沿っている必要があります。

## Before Opening a PR

- 既存 Issue や README の制約を確認してください
- 変更はできるだけ小さく保ってください
- 辞書データそのものや再配布条件が不明な生成物は追加しないでください
- 依存 fork や patch を更新する場合は、理由と upstream との差分を説明してください

## Development Notes

- まず `decoder -> resolver -> encoder` のどこを変えるのかを明確にしてください
- UTF-8 の compiled MeCab 0.996 辞書を前提にした既存の制約を、根拠なしに広げないでください
- examples や README に出てくるローカル辞書パスは公開リポジトリには含まれない前提です

## Validation

変更した範囲に応じて、少なくとも関連するチェックを実行してください。

```bash
cargo test
```

`vibrato-export` や `lindera-export` に影響する変更では、必要な feature を有効にした確認もお願いします。

```bash
cargo test --features vibrato-export
cargo build --release --features "vibrato-export lindera-export" --bin mecab-dic-converter
```

公開 PR には、何を変えたか、なぜ必要か、どこまで確認したかを簡潔に書いてください。