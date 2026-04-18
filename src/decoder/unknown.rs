use std::path::{Path, PathBuf};

use thiserror::Error;

use crate::decoder::char_property::{
    CHAR_PROPERTY_FILE_NAME, CharPropertyFile, CharPropertyParseError, CharPropertyView,
    DecodedCharInfo,
};
use crate::decoder::darts::DartsSearchError;
use crate::decoder::dic::{DictionaryParseError, DictionaryTrieValue, RawToken};
use crate::decoder::resource::{
    DEFAULT_MAX_GROUPING_SIZE, DictionaryResourceError, UnknownDictionaryResources,
};

/// Errors raised while wiring `char.bin` categories to `unk.dic` token ranges.
#[derive(Debug, Error)]
pub enum UnknownWordDecodeError {
    #[error(transparent)]
    Resource(#[from] DictionaryResourceError),
    #[error(transparent)]
    CharProperty(#[from] CharPropertyParseError),
    #[error(transparent)]
    Dictionary(#[from] DictionaryParseError),
    #[error(transparent)]
    Darts(#[from] DartsSearchError),
    #[error("missing unknown-category trie entry for {category_name}")]
    MissingCategoryMapping { category_name: String },
    #[error("default_type {default_type} is out of bounds for {category_count} categories")]
    InvalidDefaultType {
        default_type: usize,
        category_count: usize,
    },
}

/// Precomputed mapping from a char category id to the unk.dic trie payload.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct UnknownCategoryMapping {
    default_type: usize,
    category_name: String,
    trie_value: DictionaryTrieValue,
}

impl UnknownCategoryMapping {
    pub fn default_type(&self) -> usize {
        self.default_type
    }

    pub fn category_name(&self) -> &str {
        &self.category_name
    }

    pub fn trie_value(&self) -> DictionaryTrieValue {
        self.trie_value
    }
}

/// Unknown-word lookup result derived from `char.bin` and `unk.dic`.
#[derive(Clone, Debug)]
pub struct UnknownWordLookup<'a> {
    category_name: &'a str,
    default_type: usize,
    surface_byte_start: usize,
    byte_len: usize,
    consumed_byte_len: usize,
    char_info: DecodedCharInfo,
    trie_value: DictionaryTrieValue,
    tokens: &'a [RawToken],
}

impl<'a> UnknownWordLookup<'a> {
    pub fn category_name(&self) -> &'a str {
        self.category_name
    }

    pub fn default_type(&self) -> usize {
        self.default_type
    }

    pub fn surface_byte_start(&self) -> usize {
        self.surface_byte_start
    }

    pub fn byte_len(&self) -> usize {
        self.byte_len
    }

    pub fn consumed_byte_len(&self) -> usize {
        self.consumed_byte_len
    }

    pub fn char_info(&self) -> DecodedCharInfo {
        self.char_info
    }

    pub fn trie_value(&self) -> DictionaryTrieValue {
        self.trie_value
    }

    pub fn tokens(&self) -> &'a [RawToken] {
        self.tokens
    }
}

/// Runtime helper that connects `char.bin` category IDs to `unk.dic` token ranges.
#[derive(Debug)]
pub struct UnknownWordDecoder {
    resources: UnknownDictionaryResources,
    char_property_path: PathBuf,
    char_property_file: CharPropertyFile,
    category_mappings: Vec<UnknownCategoryMapping>,
    max_grouping_size: usize,
}

impl UnknownWordDecoder {
    pub fn open(root: impl AsRef<Path>) -> Result<Self, UnknownWordDecodeError> {
        let root = root.as_ref().to_path_buf();
        let resources = UnknownDictionaryResources::open(&root)?;
        let max_grouping_size = resources
            .max_grouping_size()?
            .unwrap_or(DEFAULT_MAX_GROUPING_SIZE);
        let char_property_path = root.join(CHAR_PROPERTY_FILE_NAME);
        let char_property_file = CharPropertyFile::open(&char_property_path)?;
        let char_property = char_property_file.parse()?;
        let unknown_dictionary = resources.unknown_dictionary()?;

        let mut category_mappings = Vec::with_capacity(char_property.category_count());
        for default_type in 0..char_property.category_count() {
            let category_name = char_property.category_name(default_type)?.to_owned();
            let match_result = unknown_dictionary
                .exact_match_search(category_name.as_bytes())?
                .ok_or_else(|| UnknownWordDecodeError::MissingCategoryMapping {
                    category_name: category_name.clone(),
                })?;
            category_mappings.push(UnknownCategoryMapping {
                default_type,
                category_name,
                trie_value: match_result.trie_value(),
            });
        }

        Ok(Self {
            resources,
            char_property_path,
            char_property_file,
            category_mappings,
            max_grouping_size,
        })
    }

    pub fn resources(&self) -> &UnknownDictionaryResources {
        &self.resources
    }

    pub fn char_property_path(&self) -> &Path {
        &self.char_property_path
    }

    pub fn category_mappings(&self) -> &[UnknownCategoryMapping] {
        &self.category_mappings
    }

    pub fn max_grouping_size(&self) -> usize {
        self.max_grouping_size
    }

    pub fn char_property(&self) -> Result<CharPropertyView<'_>, UnknownWordDecodeError> {
        Ok(self.char_property_file.parse()?)
    }

    pub fn lookup<'a>(
        &'a self,
        input: &str,
    ) -> Result<Option<UnknownWordLookup<'a>>, UnknownWordDecodeError> {
        Ok(self.lookup_candidates(input, false)?.into_iter().next())
    }

    pub fn lookup_candidates<'a>(
        &'a self,
        input: &str,
        has_normal_candidates: bool,
    ) -> Result<Vec<UnknownWordLookup<'a>>, UnknownWordDecodeError> {
        if input.is_empty() {
            return Ok(Vec::new());
        }

        let char_property = self.char_property_file.parse()?;
        let space = char_property.char_info_for_codepoint(u32::from(b' '))?;
        let boundary = char_property.seek_to_other_type(input, space)?;
        let Some(lookup) = boundary.next() else {
            return Ok(Vec::new());
        };

        let default_type = lookup.info().default_type() as usize;
        let mapping = self.category_mappings.get(default_type).ok_or(
            UnknownWordDecodeError::InvalidDefaultType {
                default_type,
                category_count: self.category_mappings.len(),
            },
        )?;
        if has_normal_candidates && !lookup.info().invoke() {
            return Ok(Vec::new());
        }

        let unknown_dictionary = self.resources.unknown_dictionary()?;
        let tokens = unknown_dictionary.tokens_for_decoded_trie_value(mapping.trie_value())?;
        let surface_byte_start = boundary.byte_offset();
        let first_end = surface_byte_start + lookup.byte_len();
        let mut candidates = Vec::new();

        let group_boundary = if lookup.info().group() {
            let grouped = char_property.seek_to_other_type(&input[first_end..], lookup.info())?;
            let grouped_end = first_end + grouped.byte_offset();
            if grouped.char_count() <= self.max_grouping_size {
                candidates.push(Self::build_lookup(
                    mapping,
                    lookup.info(),
                    surface_byte_start,
                    grouped_end - surface_byte_start,
                    tokens,
                ));
            }
            Some(grouped_end)
        } else {
            None
        };

        let mut candidate_end = first_end;
        for _ in 1..=usize::from(lookup.info().length()) {
            if candidate_end > input.len() {
                break;
            }
            if Some(candidate_end) != group_boundary {
                candidates.push(Self::build_lookup(
                    mapping,
                    lookup.info(),
                    surface_byte_start,
                    candidate_end - surface_byte_start,
                    tokens,
                ));
            }

            let Some(next_lookup) =
                char_property.char_info_for_utf8_prefix(&input[candidate_end..])?
            else {
                break;
            };
            if !lookup.info().is_kind_of(next_lookup.info()) {
                break;
            }

            candidate_end += next_lookup.byte_len();
        }

        if candidates.is_empty() {
            candidates.push(Self::build_lookup(
                mapping,
                lookup.info(),
                surface_byte_start,
                first_end - surface_byte_start,
                tokens,
            ));
        }

        candidates.reverse();
        Ok(candidates)
    }

    fn build_lookup<'a>(
        mapping: &'a UnknownCategoryMapping,
        char_info: DecodedCharInfo,
        surface_byte_start: usize,
        byte_len: usize,
        tokens: &'a [RawToken],
    ) -> UnknownWordLookup<'a> {
        UnknownWordLookup {
            category_name: mapping.category_name(),
            default_type: mapping.default_type(),
            surface_byte_start,
            byte_len,
            consumed_byte_len: surface_byte_start + byte_len,
            char_info,
            trie_value: mapping.trie_value(),
            tokens,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::decoder::normal::NormalWordDecoder;

    #[test]
    fn opens_checked_in_unknown_word_decoder_when_available() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("mecab-dicts")
            .join("unidic-novel-v202512");
        if !root.exists() {
            return;
        }

        let decoder = UnknownWordDecoder::open(&root)
            .expect("unknown word decoder should open checked-in resources");
        let lookup = decoder
            .lookup("0")
            .expect("lookup should succeed")
            .expect("lookup should produce a category");
        let direct = decoder
            .resources()
            .unknown_dictionary()
            .expect("unk.dic should parse")
            .exact_match_search(b"NUMERIC")
            .expect("exact match should succeed")
            .expect("NUMERIC should exist in unk.dic");

        assert_eq!(lookup.category_name(), "NUMERIC");
        assert_eq!(lookup.default_type(), 4);
        assert_eq!(lookup.surface_byte_start(), 0);
        assert_eq!(lookup.byte_len(), 1);
        assert_eq!(lookup.consumed_byte_len(), 1);
        assert!(lookup.char_info().group());
        assert!(lookup.char_info().invoke());
        assert_eq!(decoder.max_grouping_size(), 10);
        assert_eq!(lookup.trie_value(), direct.trie_value());
        assert_eq!(lookup.tokens(), direct.tokens());
    }

    #[test]
    fn returns_none_for_empty_input() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("mecab-dicts")
            .join("unidic-novel-v202512");
        if !root.exists() {
            return;
        }

        let decoder = UnknownWordDecoder::open(&root)
            .expect("unknown word decoder should open checked-in resources");
        assert!(
            decoder
                .lookup("")
                .expect("empty lookup should succeed")
                .is_none()
        );
    }

    #[test]
    fn suppresses_non_invoke_unknown_candidates_when_normal_words_exist() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("mecab-dicts")
            .join("unidic-novel-v202512");
        if !root.exists() {
            return;
        }

        let normal_decoder = NormalWordDecoder::open(&root)
            .expect("normal word decoder should open checked-in resources");
        let normal_candidates = normal_decoder
            .lookup("の")
            .expect("normal lookup should succeed");
        assert!(!normal_candidates.is_empty());

        let unknown_decoder = UnknownWordDecoder::open(&root)
            .expect("unknown word decoder should open checked-in resources");
        let unknown_candidates = unknown_decoder
            .lookup_candidates("の", !normal_candidates.is_empty())
            .expect("unknown lookup should succeed");

        assert!(unknown_candidates.is_empty());
    }

    #[test]
    fn groups_hiragana_candidates_when_normal_words_are_absent() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("mecab-dicts")
            .join("unidic-novel-v202512");
        if !root.exists() {
            return;
        }

        let decoder = UnknownWordDecoder::open(&root)
            .expect("unknown word decoder should open checked-in resources");
        let candidates = decoder
            .lookup_candidates("あい", false)
            .expect("unknown lookup should succeed");

        assert_eq!(candidates.len(), 2);
        assert_eq!(candidates[0].category_name(), "HIRAGANA");
        assert_eq!(candidates[0].byte_len(), "あ".len());
        assert_eq!(candidates[1].byte_len(), "あい".len());
    }

    #[test]
    fn respects_max_grouping_size_for_long_numeric_runs() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("mecab-dicts")
            .join("unidic-novel-v202512");
        if !root.exists() {
            return;
        }

        let decoder = UnknownWordDecoder::open(&root)
            .expect("unknown word decoder should open checked-in resources");
        let within_limit = decoder
            .lookup_candidates("12345678901", false)
            .expect("numeric unknown lookup should succeed");
        let over_limit = decoder
            .lookup_candidates("123456789012", false)
            .expect("numeric unknown lookup should succeed");

        assert_eq!(within_limit.len(), 1);
        assert_eq!(within_limit[0].category_name(), "NUMERIC");
        assert_eq!(within_limit[0].byte_len(), 11);
        assert_eq!(over_limit.len(), 1);
        assert_eq!(over_limit[0].byte_len(), 1);
    }
}
