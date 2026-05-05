use std::path::{Path, PathBuf};

use thiserror::Error;

use crate::decoder::char_property::{
    CHAR_PROPERTY_FILE_NAME, CharPropertyFile, CharPropertyParseError, CharPropertyView,
    DecodedCharInfo,
};
use crate::decoder::dic::{
    DictionaryFile, DictionaryKind, DictionaryParseError, DictionaryTrieValue, DictionaryView,
    RawToken,
};
use crate::decoder::resource::SYS_DIC_FILE_NAME;

/// Errors raised while building normal-word candidates from `sys.dic`.
#[derive(Debug, Error)]
pub enum NormalWordDecodeError {
    #[error(transparent)]
    CharProperty(#[from] CharPropertyParseError),
    #[error(transparent)]
    Dictionary(#[from] DictionaryParseError),
    #[error("unexpected dictionary kind in {path}: expected {expected:?}, got {actual:?}")]
    UnexpectedDictionaryKind {
        path: PathBuf,
        expected: DictionaryKind,
        actual: Option<DictionaryKind>,
    },
    #[error("default_type {default_type} is out of bounds for {category_count} categories")]
    InvalidDefaultType {
        default_type: usize,
        category_count: usize,
    },
}

/// A MeCab-like normal-word candidate resolved from `sys.dic`.
#[derive(Clone, Debug)]
pub struct NormalWordCandidate<'a> {
    category_name: &'a str,
    default_type: usize,
    surface_byte_start: usize,
    byte_len: usize,
    consumed_byte_len: usize,
    char_info: DecodedCharInfo,
    trie_value: DictionaryTrieValue,
    tokens: &'a [RawToken],
}

impl<'a> NormalWordCandidate<'a> {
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

/// Runtime helper that resolves MeCab-style normal-word candidates from `sys.dic`.
#[derive(Debug)]
pub struct NormalWordDecoder {
    system_dictionary_path: PathBuf,
    system_dictionary_file: DictionaryFile,
    char_property_path: PathBuf,
    char_property_file: CharPropertyFile,
    category_names: Vec<String>,
}

impl NormalWordDecoder {
    pub fn open(root: impl AsRef<Path>) -> Result<Self, NormalWordDecodeError> {
        let root = root.as_ref().to_path_buf();
        let system_dictionary_path = root.join(SYS_DIC_FILE_NAME);
        let system_dictionary_file = DictionaryFile::open(&system_dictionary_path)?;
        let system_dictionary = system_dictionary_file.parse()?;
        if system_dictionary.kind() != Some(DictionaryKind::System) {
            return Err(NormalWordDecodeError::UnexpectedDictionaryKind {
                path: system_dictionary_path.clone(),
                expected: DictionaryKind::System,
                actual: system_dictionary.kind(),
            });
        }

        let char_property_path = root.join(CHAR_PROPERTY_FILE_NAME);
        let char_property_file = CharPropertyFile::open(&char_property_path)?;
        let char_property = char_property_file.parse()?;
        let mut category_names = Vec::with_capacity(char_property.category_count());
        for index in 0..char_property.category_count() {
            category_names.push(char_property.category_name(index)?.to_owned());
        }

        Ok(Self {
            system_dictionary_path,
            system_dictionary_file,
            char_property_path,
            char_property_file,
            category_names,
        })
    }

    pub fn system_dictionary_path(&self) -> &Path {
        &self.system_dictionary_path
    }

    pub fn char_property_path(&self) -> &Path {
        &self.char_property_path
    }

    pub fn category_names(&self) -> &[String] {
        &self.category_names
    }

    pub fn system_dictionary(&self) -> Result<DictionaryView<'_>, NormalWordDecodeError> {
        Ok(self.system_dictionary_file.parse()?)
    }

    pub fn char_property(&self) -> Result<CharPropertyView<'_>, NormalWordDecodeError> {
        Ok(self.char_property_file.parse()?)
    }

    pub fn lookup<'a>(
        &'a self,
        input: &str,
    ) -> Result<Vec<NormalWordCandidate<'a>>, NormalWordDecodeError> {
        if input.is_empty() {
            return Ok(Vec::new());
        }

        let char_property = self.char_property_file.parse()?;
        let space = char_property.char_info_for_codepoint(u32::from(b' '))?;
        let boundary = char_property.seek_to_other_type(input, space)?;
        let Some(first_lookup) = boundary.next() else {
            return Ok(Vec::new());
        };

        let default_type = usize::from(first_lookup.info().default_type());
        let category_name = self.category_names.get(default_type).ok_or(
            NormalWordDecodeError::InvalidDefaultType {
                default_type,
                category_count: self.category_names.len(),
            },
        )?;
        let system_dictionary = self.system_dictionary_file.parse()?;
        let mut candidates = Vec::new();
        for result in
            system_dictionary.common_prefix_search(&input.as_bytes()[boundary.byte_offset()..])?
        {
            candidates.push(NormalWordCandidate {
                category_name,
                default_type,
                surface_byte_start: boundary.byte_offset(),
                byte_len: result.match_length(),
                consumed_byte_len: boundary.byte_offset() + result.match_length(),
                char_info: first_lookup.info(),
                trie_value: result.trie_value(),
                tokens: result.tokens(),
            });
        }

        candidates.reverse();
        Ok(candidates)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opens_checked_in_normal_word_decoder_when_available() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("mecab-dicts")
            .join("unidic-novel-v202512");
        if !root.exists() {
            return;
        }

        let decoder = NormalWordDecoder::open(&root)
            .expect("normal word decoder should open checked-in resources");
        let candidates = decoder.lookup(" の").expect("lookup should succeed");
        let candidate = candidates
            .first()
            .expect("'の' should resolve to at least one sys.dic candidate");

        assert_eq!(candidate.category_name(), "HIRAGANA");
        assert_eq!(candidate.default_type(), 6);
        assert_eq!(candidate.surface_byte_start(), 1);
        assert_eq!(candidate.byte_len(), "の".len());
        assert_eq!(candidate.consumed_byte_len(), 1 + "の".len());
        assert_eq!(candidate.char_info().default_type(), 6);
        assert!(!candidate.tokens().is_empty());
    }
}
