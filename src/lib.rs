pub mod decoder;
pub mod encoder;
pub mod resolver;

pub use decoder::dic::{
    DARTS_UNIT_SIZE, DIC_VERSION, DICTIONARY_HEADER_SIZE, DICTIONARY_MAGIC_ID,
    DICTIONARY_MIN_FILE_SIZE, DictionaryFile, DictionaryKind, DictionaryParseError,
    DictionarySectionOffsets, DictionaryTrieValue, DictionaryView, RawDictionaryHeader, RawToken,
    TOKEN_RECORD_SIZE, TRIE_VALUE_COUNT_MASK, TRIE_VALUE_TOKEN_INDEX_SHIFT,
};
pub use decoder::resource::{
    DICRC_FILE_NAME, DictionaryConfig, DictionaryResourceError, UNK_DIC_FILE_NAME,
    UnknownDictionaryResources,
};
