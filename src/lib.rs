pub mod decoder;
pub mod encoder;
pub mod resolver;

#[cfg(feature = "lindera-export")]
pub use encoder::{
    LinderaEncodeError, LinderaEncodeProgress, LinderaEncodeProgressUnit, LinderaEncodeStage,
    LinderaEncoder,
};

#[cfg(feature = "vibrato-export")]
pub use encoder::{
    DEFAULT_ZSTD_COMPRESSION_LEVEL, VibratoRkyvEncodeError, VibratoRkyvEncodeProgress,
    VibratoRkyvEncodeProgressUnit, VibratoRkyvEncodeStage, VibratoRkyvEncoder,
};

pub use decoder::char_property::{
    CHAR_INFO_TABLE_LEN, CHAR_PROPERTY_FILE_NAME, CharPropertyFile, CharPropertyLookup,
    CharPropertyParseError, CharPropertyView, CharTypeBoundary, DecodedCharInfo,
};
pub use decoder::darts::{DartsSearchError, DartsSearchResult, DartsUnitView, RawDartsUnit};
pub use decoder::dic::{
    DARTS_UNIT_SIZE, DIC_VERSION, DICTIONARY_HEADER_SIZE, DICTIONARY_MAGIC_ID,
    DICTIONARY_MIN_FILE_SIZE, DictionaryFile, DictionaryKind, DictionaryParseError,
    DictionarySearchResult, DictionarySectionOffsets, DictionaryTrieValue, DictionaryView,
    RawDictionaryHeader, RawToken, TOKEN_RECORD_SIZE, TRIE_VALUE_COUNT_MASK,
    TRIE_VALUE_TOKEN_INDEX_SHIFT,
};
pub use decoder::matrix::{
    MATRIX_FILE_NAME, MATRIX_HEADER_SIZE, MatrixFile, MatrixParseError, MatrixView, RawMatrixHeader,
};
pub use decoder::normal::{NormalWordCandidate, NormalWordDecodeError, NormalWordDecoder};
pub use decoder::resource::{
    DEFAULT_MAX_GROUPING_SIZE, DICRC_FILE_NAME, DictionaryConfig, DictionaryResourceError,
    SYS_DIC_FILE_NAME, UNK_DIC_FILE_NAME, UnknownDictionaryResources,
};
pub use decoder::unknown::{
    UnknownCategoryMapping, UnknownWordDecodeError, UnknownWordDecoder, UnknownWordLookup,
};
pub use resolver::{
    CharCategoryAttributes, CharCategoryDefinition, CharDefDocument, CharDefExportError,
    CharDefResolver, CharRangeMapping, CompileInputExportError, CompileInputResolver,
    DEFAULT_DEBUG_FEATURE_FIELD_NAMES, DebugCsvHeader, DebugCsvResolver, DebugCsvResolverError,
    DebugCsvRow, DebugDictionaryCsvTarget, MatrixDefExportError, MatrixDefOutputMode,
    MatrixDefResolver, TokenCandidateSource, build_char_def_document, render_char_def_document,
    render_debug_csv_rows, render_debug_csv_rows_with_header, validate_matrix_against_dictionary,
    write_char_def_document, write_matrix_def_from_views,
};
