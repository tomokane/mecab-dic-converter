use std::{
    fmt,
    fs::File,
    path::{Path, PathBuf},
    str,
};

use memmap2::{Mmap, MmapOptions};
use thiserror::Error;
use zerocopy::byteorder::little_endian::{I16, U16, U32};
use zerocopy::{AsBytes, FromBytes, FromZeroes, Unaligned};

use crate::decoder::darts::{DartsSearchError, DartsSearchResult, DartsUnitView};

pub const DICTIONARY_MAGIC_ID: u32 = 0xef718f77;
pub const DIC_VERSION: u32 = 102;
pub const DICTIONARY_MIN_FILE_SIZE: usize = 100;
pub const DARTS_UNIT_SIZE: usize = 8;
pub const DICTIONARY_HEADER_SIZE: usize = std::mem::size_of::<RawDictionaryHeader>();
pub const TOKEN_RECORD_SIZE: usize = std::mem::size_of::<RawToken>();
pub const TRIE_VALUE_TOKEN_INDEX_SHIFT: u32 = 8;
pub const TRIE_VALUE_COUNT_MASK: u32 = 0xff;

const _: [(); 72] = [(); DICTIONARY_HEADER_SIZE];
const _: [(); 16] = [(); TOKEN_RECORD_SIZE];

/// Errors produced while parsing a compiled MeCab dictionary file.
#[derive(Debug, Error)]
pub enum DictionaryParseError {
    #[error("failed to open {path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("dictionary file is too small: expected at least {minimum} bytes, got {actual}")]
    FileTooSmall { minimum: usize, actual: usize },
    #[error("failed to borrow the fixed dictionary header from the file prefix")]
    InvalidHeaderLayout,
    #[error("invalid dictionary magic: expected {expected:#010x}, got {actual:#010x}")]
    InvalidMagicNumber { expected: u32, actual: u32 },
    #[error("unsupported dictionary version: expected {expected}, got {actual}")]
    UnsupportedDictionaryVersion { expected: u32, actual: u32 },
    #[error("invalid UTF-8 in the header charset: {source}")]
    InvalidUtf8 {
        #[source]
        source: str::Utf8Error,
    },
    #[error("unsupported dictionary charset: {found}")]
    UnsupportedEncoding { found: String },
    #[error("invalid {section} alignment: section size {size} is not a multiple of {alignment}")]
    InvalidAlignment {
        section: &'static str,
        size: usize,
        alignment: usize,
    },
    #[error("offset computation for the {section} section overflowed")]
    OffsetOverflow { section: &'static str },
    #[error("unexpected end of file: needed at least {expected} bytes, got {actual}")]
    UnexpectedEndOfFile { expected: usize, actual: usize },
    #[error("unexpected trailing bytes: parsed {expected_end} bytes from a {actual}-byte file")]
    UnexpectedTrailingBytes { expected_end: usize, actual: usize },
    #[error("token section count mismatch: lexsize={lexicon_size}, token_records={token_records}")]
    InvalidTokenCount {
        lexicon_size: u32,
        token_records: usize,
    },
    #[error("failed to borrow the token section as 16-byte records")]
    InvalidTokenLayout,
    #[error("failed to borrow the trie section as Darts units")]
    InvalidTrieLayout,
    #[error(transparent)]
    TrieSearch(#[from] DartsSearchError),
    #[error(
        "invalid token range decoded from trie value: start={start}, count={count}, lexicon_size={lexicon_size}"
    )]
    InvalidTokenRange {
        start: usize,
        count: usize,
        lexicon_size: usize,
    },
    #[error("invalid feature offset {offset} for a feature buffer of {feature_size} bytes")]
    InvalidFeatureOffset { offset: usize, feature_size: usize },
    #[error("missing NUL terminator for feature string starting at offset {offset}")]
    UnterminatedFeature { offset: usize },
    #[error("invalid UTF-8 in the feature string at offset {offset}: {source}")]
    InvalidFeatureText {
        offset: usize,
        #[source]
        source: str::Utf8Error,
    },
}

/// On-disk dictionary kind values used by MeCab.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DictionaryKind {
    System,
    User,
    Unknown,
}

impl DictionaryKind {
    pub fn from_raw(raw: u32) -> Option<Self> {
        match raw {
            0 => Some(Self::System),
            1 => Some(Self::User),
            2 => Some(Self::Unknown),
            _ => None,
        }
    }
}

/// Byte offsets for the variable-size payload sections in a compiled `.dic` file.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DictionarySectionOffsets {
    pub trie_start: usize,
    pub token_start: usize,
    pub feature_start: usize,
    pub end: usize,
}

/// Decoded Darts result value used by MeCab to reference token ranges.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DictionaryTrieValue {
    raw: u32,
    token_start: usize,
    token_count: usize,
}

impl DictionaryTrieValue {
    pub fn decode(raw: u32) -> Self {
        Self {
            raw,
            token_start: (raw >> TRIE_VALUE_TOKEN_INDEX_SHIFT) as usize,
            token_count: (raw & TRIE_VALUE_COUNT_MASK) as usize,
        }
    }

    pub fn raw(&self) -> u32 {
        self.raw
    }

    pub fn token_start(&self) -> usize {
        self.token_start
    }

    pub fn token_count(&self) -> usize {
        self.token_count
    }

    pub fn token_end(&self) -> Option<usize> {
        self.token_start.checked_add(self.token_count)
    }
}

/// Dictionary search result with both trie payload and resolved token slice.
#[derive(Clone, Debug)]
pub struct DictionarySearchResult<'a> {
    trie_value: DictionaryTrieValue,
    match_length: usize,
    tokens: &'a [RawToken],
}

impl<'a> DictionarySearchResult<'a> {
    pub fn trie_value(&self) -> DictionaryTrieValue {
        self.trie_value
    }

    pub fn match_length(&self) -> usize {
        self.match_length
    }

    pub fn tokens(&self) -> &'a [RawToken] {
        self.tokens
    }
}

/// Fixed 72-byte header written at the beginning of MeCab `.dic` files.
#[derive(AsBytes, Clone, Copy, Debug, Eq, FromBytes, FromZeroes, PartialEq, Unaligned)]
#[repr(C)]
pub struct RawDictionaryHeader {
    magic: U32,
    version: U32,
    dictionary_type: U32,
    lexicon_size: U32,
    left_context_size: U32,
    right_context_size: U32,
    double_array_size: U32,
    token_section_size: U32,
    feature_section_size: U32,
    dummy: U32,
    charset: [u8; 32],
}

impl RawDictionaryHeader {
    pub fn magic(&self) -> u32 {
        self.magic.get()
    }

    pub fn version(&self) -> u32 {
        self.version.get()
    }

    pub fn dictionary_type(&self) -> u32 {
        self.dictionary_type.get()
    }

    pub fn lexicon_size(&self) -> u32 {
        self.lexicon_size.get()
    }

    pub fn left_context_size(&self) -> u32 {
        self.left_context_size.get()
    }

    pub fn right_context_size(&self) -> u32 {
        self.right_context_size.get()
    }

    pub fn double_array_size(&self) -> u32 {
        self.double_array_size.get()
    }

    pub fn token_section_size(&self) -> u32 {
        self.token_section_size.get()
    }

    pub fn feature_section_size(&self) -> u32 {
        self.feature_section_size.get()
    }

    pub fn dummy(&self) -> u32 {
        self.dummy.get()
    }

    pub fn charset_bytes(&self) -> &[u8; 32] {
        &self.charset
    }
}

/// Fixed 16-byte token record stored in the `.dic` token section.
#[derive(AsBytes, Clone, Copy, Debug, Eq, FromBytes, FromZeroes, PartialEq, Unaligned)]
#[repr(C)]
pub struct RawToken {
    left_context_id: U16,
    right_context_id: U16,
    part_of_speech_id: U16,
    word_cost: I16,
    feature_offset: U32,
    compound: U32,
}

impl RawToken {
    pub fn left_context_id(&self) -> u16 {
        self.left_context_id.get()
    }

    pub fn right_context_id(&self) -> u16 {
        self.right_context_id.get()
    }

    pub fn part_of_speech_id(&self) -> u16 {
        self.part_of_speech_id.get()
    }

    pub fn word_cost(&self) -> i16 {
        self.word_cost.get()
    }

    pub fn feature_offset(&self) -> u32 {
        self.feature_offset.get()
    }

    pub fn compound(&self) -> u32 {
        self.compound.get()
    }
}

/// Memory-mapped compiled dictionary file.
pub struct DictionaryFile {
    mmap: Mmap,
}

impl DictionaryFile {
    /// Opens and memory-maps a compiled dictionary file.
    pub fn open(path: impl AsRef<Path>) -> Result<Self, DictionaryParseError> {
        let path_ref = path.as_ref();
        let file = File::open(path_ref).map_err(|source| DictionaryParseError::Io {
            path: path_ref.to_path_buf(),
            source,
        })?;
        // SAFETY: The mapping is read-only and the file descriptor outlives the map creation.
        let mmap = unsafe { MmapOptions::new().map(&file) }.map_err(|source| {
            DictionaryParseError::Io {
                path: path_ref.to_path_buf(),
                source,
            }
        })?;

        Ok(Self { mmap })
    }

    /// Returns the raw file bytes.
    pub fn bytes(&self) -> &[u8] {
        &self.mmap
    }

    /// Parses the mapped file into borrowed header and section views.
    pub fn parse(&self) -> Result<DictionaryView<'_>, DictionaryParseError> {
        DictionaryView::parse(&self.mmap)
    }
}

impl fmt::Debug for DictionaryFile {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("DictionaryFile")
            .field("len", &self.mmap.len())
            .finish()
    }
}

/// Borrowed view of a parsed compiled dictionary file.
#[derive(Clone, Debug)]
pub struct DictionaryView<'a> {
    header: &'a RawDictionaryHeader,
    section_offsets: DictionarySectionOffsets,
    trie_bytes: &'a [u8],
    trie: DartsUnitView<'a>,
    tokens: &'a [RawToken],
    feature_bytes: &'a [u8],
    charset: &'a str,
}

impl<'a> DictionaryView<'a> {
    /// Parses a byte slice as a compiled MeCab `.dic` file.
    pub fn parse(bytes: &'a [u8]) -> Result<Self, DictionaryParseError> {
        if bytes.len() < DICTIONARY_MIN_FILE_SIZE {
            return Err(DictionaryParseError::FileTooSmall {
                minimum: DICTIONARY_MIN_FILE_SIZE,
                actual: bytes.len(),
            });
        }

        let header = RawDictionaryHeader::ref_from_prefix(bytes)
            .ok_or(DictionaryParseError::InvalidHeaderLayout)?;
        let charset = parse_charset(header.charset_bytes())?;
        if !is_utf8_charset(charset) {
            return Err(DictionaryParseError::UnsupportedEncoding {
                found: charset.to_owned(),
            });
        }

        let expected_magic = (bytes.len() as u32) ^ DICTIONARY_MAGIC_ID;
        if header.magic() != expected_magic {
            return Err(DictionaryParseError::InvalidMagicNumber {
                expected: expected_magic,
                actual: header.magic(),
            });
        }
        if header.version() != DIC_VERSION {
            return Err(DictionaryParseError::UnsupportedDictionaryVersion {
                expected: DIC_VERSION,
                actual: header.version(),
            });
        }

        let trie_size = usize::try_from(header.double_array_size())
            .map_err(|_| DictionaryParseError::OffsetOverflow { section: "trie" })?;
        let token_size = usize::try_from(header.token_section_size())
            .map_err(|_| DictionaryParseError::OffsetOverflow { section: "token" })?;
        let feature_size = usize::try_from(header.feature_section_size())
            .map_err(|_| DictionaryParseError::OffsetOverflow { section: "feature" })?;

        if trie_size % DARTS_UNIT_SIZE != 0 {
            return Err(DictionaryParseError::InvalidAlignment {
                section: "trie",
                size: trie_size,
                alignment: DARTS_UNIT_SIZE,
            });
        }
        if token_size % TOKEN_RECORD_SIZE != 0 {
            return Err(DictionaryParseError::InvalidAlignment {
                section: "token",
                size: token_size,
                alignment: TOKEN_RECORD_SIZE,
            });
        }

        let token_count = token_size / TOKEN_RECORD_SIZE;
        if token_count != header.lexicon_size() as usize {
            return Err(DictionaryParseError::InvalidTokenCount {
                lexicon_size: header.lexicon_size(),
                token_records: token_count,
            });
        }

        let trie_start = DICTIONARY_HEADER_SIZE;
        let token_start = trie_start
            .checked_add(trie_size)
            .ok_or(DictionaryParseError::OffsetOverflow { section: "token" })?;
        let feature_start = token_start
            .checked_add(token_size)
            .ok_or(DictionaryParseError::OffsetOverflow { section: "feature" })?;
        let end = feature_start
            .checked_add(feature_size)
            .ok_or(DictionaryParseError::OffsetOverflow { section: "end" })?;

        if end > bytes.len() {
            return Err(DictionaryParseError::UnexpectedEndOfFile {
                expected: end,
                actual: bytes.len(),
            });
        }
        if end < bytes.len() {
            return Err(DictionaryParseError::UnexpectedTrailingBytes {
                expected_end: end,
                actual: bytes.len(),
            });
        }

        let trie_bytes = &bytes[trie_start..token_start];
        let trie = DartsUnitView::from_bytes(trie_bytes)
            .map_err(|_| DictionaryParseError::InvalidTrieLayout)?;
        let token_bytes = &bytes[token_start..feature_start];
        let tokens =
            RawToken::slice_from(token_bytes).ok_or(DictionaryParseError::InvalidTokenLayout)?;
        let feature_bytes = &bytes[feature_start..end];

        Ok(Self {
            header,
            section_offsets: DictionarySectionOffsets {
                trie_start,
                token_start,
                feature_start,
                end,
            },
            trie_bytes,
            trie,
            tokens,
            feature_bytes,
            charset,
        })
    }

    pub fn header(&self) -> &'a RawDictionaryHeader {
        self.header
    }

    pub fn kind(&self) -> Option<DictionaryKind> {
        DictionaryKind::from_raw(self.header.dictionary_type())
    }

    pub fn charset(&self) -> &'a str {
        self.charset
    }

    pub fn section_offsets(&self) -> DictionarySectionOffsets {
        self.section_offsets
    }

    pub fn trie_bytes(&self) -> &'a [u8] {
        self.trie_bytes
    }

    pub fn trie(&self) -> DartsUnitView<'a> {
        self.trie
    }

    pub fn exact_match_search(
        &self,
        key: &[u8],
    ) -> Result<Option<DictionarySearchResult<'a>>, DictionaryParseError> {
        let result = self.trie.exact_match_search(key)?;
        self.map_search_result(result)
    }

    pub fn common_prefix_search(
        &self,
        key: &[u8],
    ) -> Result<Vec<DictionarySearchResult<'a>>, DictionaryParseError> {
        let results = self.trie.common_prefix_search(key)?;
        results
            .into_iter()
            .map(|result| {
                self.map_search_result(Some(result))
                    .map(|mapped| mapped.expect("search result should exist"))
            })
            .collect()
    }

    pub fn decode_trie_value(
        &self,
        value: u32,
    ) -> Result<DictionaryTrieValue, DictionaryParseError> {
        let decoded = DictionaryTrieValue::decode(value);
        let Some(token_end) = decoded.token_end() else {
            return Err(DictionaryParseError::InvalidTokenRange {
                start: decoded.token_start(),
                count: decoded.token_count(),
                lexicon_size: self.tokens.len(),
            });
        };

        if decoded.token_count() == 0 || token_end > self.tokens.len() {
            return Err(DictionaryParseError::InvalidTokenRange {
                start: decoded.token_start(),
                count: decoded.token_count(),
                lexicon_size: self.tokens.len(),
            });
        }

        Ok(decoded)
    }

    pub fn tokens_for_trie_value(
        &self,
        value: u32,
    ) -> Result<&'a [RawToken], DictionaryParseError> {
        let decoded = self.decode_trie_value(value)?;
        self.tokens_for_decoded_trie_value(decoded)
    }

    pub fn tokens_for_decoded_trie_value(
        &self,
        decoded: DictionaryTrieValue,
    ) -> Result<&'a [RawToken], DictionaryParseError> {
        let token_end = decoded
            .token_end()
            .ok_or(DictionaryParseError::InvalidTokenRange {
                start: decoded.token_start(),
                count: decoded.token_count(),
                lexicon_size: self.tokens.len(),
            })?;
        if decoded.token_count() == 0 || token_end > self.tokens.len() {
            return Err(DictionaryParseError::InvalidTokenRange {
                start: decoded.token_start(),
                count: decoded.token_count(),
                lexicon_size: self.tokens.len(),
            });
        }

        Ok(&self.tokens[decoded.token_start()..token_end])
    }

    pub fn tokens(&self) -> &'a [RawToken] {
        self.tokens
    }

    pub fn feature_bytes(&self) -> &'a [u8] {
        self.feature_bytes
    }

    pub fn feature_for_token(&self, token: &RawToken) -> Result<&'a str, DictionaryParseError> {
        let offset = usize::try_from(token.feature_offset()).map_err(|_| {
            DictionaryParseError::InvalidFeatureOffset {
                offset: usize::MAX,
                feature_size: self.feature_bytes.len(),
            }
        })?;
        let bytes =
            self.feature_bytes
                .get(offset..)
                .ok_or(DictionaryParseError::InvalidFeatureOffset {
                    offset,
                    feature_size: self.feature_bytes.len(),
                })?;
        let end = bytes
            .iter()
            .position(|byte| *byte == 0)
            .ok_or(DictionaryParseError::UnterminatedFeature { offset })?;
        str::from_utf8(&bytes[..end])
            .map_err(|source| DictionaryParseError::InvalidFeatureText { offset, source })
    }

    fn map_search_result(
        &self,
        result: Option<DartsSearchResult>,
    ) -> Result<Option<DictionarySearchResult<'a>>, DictionaryParseError> {
        let Some(result) = result else {
            return Ok(None);
        };
        let trie_value = self.decode_trie_value(result.value())?;
        let tokens = self.tokens_for_decoded_trie_value(trie_value)?;
        Ok(Some(DictionarySearchResult {
            trie_value,
            match_length: result.length(),
            tokens,
        }))
    }
}

fn parse_charset(charset: &[u8; 32]) -> Result<&str, DictionaryParseError> {
    let end = charset
        .iter()
        .position(|byte| *byte == 0)
        .unwrap_or(charset.len());
    str::from_utf8(&charset[..end]).map_err(|source| DictionaryParseError::InvalidUtf8 { source })
}

fn is_utf8_charset(charset: &str) -> bool {
    let normalized: String = charset
        .chars()
        .filter(|character| *character != '-' && *character != '_')
        .flat_map(char::to_lowercase)
        .collect();
    normalized == "utf8"
}

#[cfg(test)]
mod tests {
    use super::*;

    fn build_dictionary_bytes(
        dictionary_type: u32,
        lexicon_size: u32,
        trie_bytes: &[u8],
        token_bytes: &[u8],
        feature_bytes: &[u8],
        charset: &str,
    ) -> Vec<u8> {
        let mut charset_bytes = [0_u8; 32];
        let charset_slice = charset.as_bytes();
        charset_bytes[..charset_slice.len()].copy_from_slice(charset_slice);

        let total_len =
            DICTIONARY_HEADER_SIZE + trie_bytes.len() + token_bytes.len() + feature_bytes.len();
        let header = RawDictionaryHeader {
            magic: U32::new((total_len as u32) ^ DICTIONARY_MAGIC_ID),
            version: U32::new(DIC_VERSION),
            dictionary_type: U32::new(dictionary_type),
            lexicon_size: U32::new(lexicon_size),
            left_context_size: U32::new(2),
            right_context_size: U32::new(3),
            double_array_size: U32::new(trie_bytes.len() as u32),
            token_section_size: U32::new(token_bytes.len() as u32),
            feature_section_size: U32::new(feature_bytes.len() as u32),
            dummy: U32::new(0),
            charset: charset_bytes,
        };

        let mut bytes = Vec::with_capacity(total_len);
        bytes.extend_from_slice(header.as_bytes());
        bytes.extend_from_slice(trie_bytes);
        bytes.extend_from_slice(token_bytes);
        bytes.extend_from_slice(feature_bytes);
        bytes
    }

    fn handcrafted_token_bytes() -> Vec<u8> {
        let first = RawToken {
            left_context_id: U16::new(10),
            right_context_id: U16::new(11),
            part_of_speech_id: U16::new(12),
            word_cost: I16::new(-123),
            feature_offset: U32::new(0),
            compound: U32::new(0),
        };
        let second = RawToken {
            left_context_id: U16::new(20),
            right_context_id: U16::new(21),
            part_of_speech_id: U16::new(22),
            word_cost: I16::new(-321),
            feature_offset: U32::new(4),
            compound: U32::new(0),
        };

        let mut bytes = Vec::with_capacity(TOKEN_RECORD_SIZE * 2);
        bytes.extend_from_slice(first.as_bytes());
        bytes.extend_from_slice(second.as_bytes());
        bytes
    }

    #[test]
    fn parses_handcrafted_dictionary_layout() {
        let trie_bytes = [0_u8; DARTS_UNIT_SIZE * 2];
        let token_bytes = handcrafted_token_bytes();
        let feature_bytes = b"foo\0bar\0";
        let bytes = build_dictionary_bytes(0, 2, &trie_bytes, &token_bytes, feature_bytes, "UTF-8");

        let view = DictionaryView::parse(&bytes).expect("handcrafted dictionary should parse");

        assert_eq!(view.kind(), Some(DictionaryKind::System));
        assert_eq!(view.charset(), "UTF-8");
        assert_eq!(view.header().lexicon_size(), 2);
        assert_eq!(
            view.section_offsets(),
            DictionarySectionOffsets {
                trie_start: DICTIONARY_HEADER_SIZE,
                token_start: DICTIONARY_HEADER_SIZE + trie_bytes.len(),
                feature_start: DICTIONARY_HEADER_SIZE + trie_bytes.len() + token_bytes.len(),
                end: bytes.len(),
            }
        );
        assert_eq!(view.trie_bytes(), trie_bytes.as_slice());
        assert_eq!(view.tokens().len(), 2);
        assert_eq!(view.tokens()[0].left_context_id(), 10);
        assert_eq!(view.tokens()[0].word_cost(), -123);
        assert_eq!(view.tokens()[1].feature_offset(), 4);
        assert_eq!(view.feature_bytes(), feature_bytes);
    }

    #[test]
    fn decodes_trie_values_into_token_ranges() {
        let trie_bytes = [0_u8; DARTS_UNIT_SIZE * 2];
        let token_bytes = handcrafted_token_bytes();
        let feature_bytes = b"foo\0bar\0";
        let bytes = build_dictionary_bytes(0, 2, &trie_bytes, &token_bytes, feature_bytes, "UTF-8");

        let view = DictionaryView::parse(&bytes).expect("handcrafted dictionary should parse");
        let decoded = view
            .decode_trie_value((1_u32 << TRIE_VALUE_TOKEN_INDEX_SHIFT) | 1)
            .expect("trie value should decode");
        let tokens = view
            .tokens_for_decoded_trie_value(decoded)
            .expect("decoded trie value should resolve");

        assert_eq!(decoded.raw(), 0x0101);
        assert_eq!(decoded.token_start(), 1);
        assert_eq!(decoded.token_count(), 1);
        assert_eq!(tokens.len(), 1);
        assert_eq!(tokens[0].part_of_speech_id(), 22);
    }

    #[test]
    fn resolves_feature_strings_from_tokens() {
        let trie_bytes = [0_u8; DARTS_UNIT_SIZE * 2];
        let token_bytes = handcrafted_token_bytes();
        let feature_bytes = b"foo\0bar\0";
        let bytes = build_dictionary_bytes(0, 2, &trie_bytes, &token_bytes, feature_bytes, "UTF-8");

        let view = DictionaryView::parse(&bytes).expect("handcrafted dictionary should parse");

        assert_eq!(
            view.feature_for_token(&view.tokens()[0])
                .expect("first token feature should decode"),
            "foo"
        );
        assert_eq!(
            view.feature_for_token(&view.tokens()[1])
                .expect("second token feature should decode"),
            "bar"
        );
    }

    #[test]
    fn rejects_out_of_bounds_trie_values() {
        let trie_bytes = [0_u8; DARTS_UNIT_SIZE * 2];
        let token_bytes = handcrafted_token_bytes();
        let feature_bytes = b"foo\0bar\0";
        let bytes = build_dictionary_bytes(0, 2, &trie_bytes, &token_bytes, feature_bytes, "UTF-8");

        let view = DictionaryView::parse(&bytes).expect("handcrafted dictionary should parse");
        let error = view
            .tokens_for_trie_value((2_u32 << TRIE_VALUE_TOKEN_INDEX_SHIFT) | 1)
            .expect_err("out-of-bounds trie value must be rejected");

        assert!(matches!(
            error,
            DictionaryParseError::InvalidTokenRange {
                start: 2,
                count: 1,
                lexicon_size: 2,
            }
        ));
    }

    #[test]
    fn rejects_unsupported_charset() {
        let trie_bytes = [0_u8; DARTS_UNIT_SIZE * 2];
        let token_bytes = vec![0_u8; TOKEN_RECORD_SIZE];
        let feature_bytes = b"x\0";
        let bytes =
            build_dictionary_bytes(0, 1, &trie_bytes, &token_bytes, feature_bytes, "EUC-JP");

        let error = DictionaryView::parse(&bytes).expect_err("non-UTF-8 charset must be rejected");

        assert!(matches!(
            error,
            DictionaryParseError::UnsupportedEncoding { found } if found == "EUC-JP"
        ));
    }

    #[test]
    fn rejects_misaligned_token_section() {
        let trie_bytes = [0_u8; DARTS_UNIT_SIZE * 2];
        let token_bytes = [0_u8; TOKEN_RECORD_SIZE - 1];
        let feature_bytes = b"x\0";
        let bytes = build_dictionary_bytes(0, 1, &trie_bytes, &token_bytes, feature_bytes, "UTF-8");

        let error = DictionaryView::parse(&bytes).expect_err("token section size must be aligned");

        assert!(matches!(
            error,
            DictionaryParseError::InvalidAlignment {
                section: "token",
                size,
                alignment: TOKEN_RECORD_SIZE,
            } if size == TOKEN_RECORD_SIZE - 1
        ));
    }

    #[test]
    fn parses_checked_in_unk_dictionary_when_available() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("mecab-dicts")
            .join("unidic-novel-v202512")
            .join("unk.dic");
        if !path.exists() {
            return;
        }

        let file = DictionaryFile::open(&path).expect("unk.dic should open");
        let view = file.parse().expect("unk.dic should parse");

        assert_eq!(view.kind(), Some(DictionaryKind::Unknown));
        assert_eq!(view.charset(), "UTF-8");
        assert_eq!(view.header().version(), DIC_VERSION);
        assert_eq!(view.header().lexicon_size(), 41);
        assert_eq!(view.header().double_array_size(), 3688);
        assert_eq!(view.header().token_section_size(), 656);
        assert_eq!(view.header().feature_section_size(), 1399);
        assert_eq!(
            view.section_offsets(),
            DictionarySectionOffsets {
                trie_start: 72,
                token_start: 3760,
                feature_start: 4416,
                end: 5815,
            }
        );

        let exact = view
            .exact_match_search(b"NUMERIC")
            .expect("exact match should succeed")
            .expect("NUMERIC should exist in unk.dic");
        assert_eq!(exact.match_length(), 7);
        assert!(!exact.tokens().is_empty());

        let prefixes = view
            .common_prefix_search(b"ALPHAX")
            .expect("common prefix search should succeed");
        assert_eq!(prefixes.len(), 1);
        assert_eq!(prefixes[0].match_length(), 5);
        assert!(!prefixes[0].tokens().is_empty());
    }

    #[test]
    fn parses_checked_in_sys_dictionary_when_available() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("mecab-dicts")
            .join("unidic-novel-v202512")
            .join("sys.dic");
        if !path.exists() {
            return;
        }

        let file = DictionaryFile::open(&path).expect("sys.dic should open");
        let view = file.parse().expect("sys.dic should parse");

        assert_eq!(view.kind(), Some(DictionaryKind::System));
        assert_eq!(view.charset(), "UTF-8");
        assert_eq!(view.header().version(), DIC_VERSION);
        assert_eq!(view.header().lexicon_size(), 1_929_474);
        assert_eq!(view.header().double_array_size(), 33_045_896);
        assert_eq!(view.header().token_section_size(), 30_871_584);
        assert_eq!(view.header().feature_section_size(), 463_712_503);
        assert_eq!(
            view.section_offsets(),
            DictionarySectionOffsets {
                trie_start: 72,
                token_start: 33_045_968,
                feature_start: 63_917_552,
                end: 527_630_055,
            }
        );
    }
}
