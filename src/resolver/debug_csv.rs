use std::path::Path;

use thiserror::Error;

use crate::decoder::dic::{DictionaryParseError, DictionaryView, RawToken};
use crate::decoder::normal::{NormalWordCandidate, NormalWordDecodeError, NormalWordDecoder};
use crate::decoder::resource::DictionaryResourceError;
use crate::decoder::unknown::{UnknownWordDecodeError, UnknownWordDecoder, UnknownWordLookup};

/// Default header names for the leading UniDic feature columns.
pub const DEFAULT_DEBUG_FEATURE_FIELD_NAMES: [&str; 16] = [
    "pos1",
    "pos2",
    "pos3",
    "pos4",
    "c_type",
    "c_form",
    "l_form",
    "lemma",
    "orth",
    "orth_base",
    "pron",
    "pron_base",
    "goshu",
    "a_type",
    "a_con_type",
    "a_mod_type",
];

/// Errors raised while resolving decoder output into debug CSV rows.
#[derive(Debug, Error)]
pub enum DebugCsvResolverError {
    #[error(transparent)]
    Normal(#[from] NormalWordDecodeError),
    #[error(transparent)]
    Unknown(#[from] UnknownWordDecodeError),
    #[error(transparent)]
    Resource(#[from] DictionaryResourceError),
    #[error(transparent)]
    Dictionary(#[from] DictionaryParseError),
    #[error("invalid surface span {start}..{end} for an input of {input_len} bytes")]
    InvalidSurfaceSpan {
        start: usize,
        end: usize,
        input_len: usize,
    },
}

/// Origin of a resolved tokenizer candidate.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TokenCandidateSource {
    Normal,
    Unknown,
}

impl TokenCandidateSource {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Normal => "normal",
            Self::Unknown => "unknown",
        }
    }

    pub fn stat_label(&self) -> &'static str {
        match self {
            Self::Normal => "MECAB_NOR_NODE",
            Self::Unknown => "MECAB_UNK_NODE",
        }
    }

    pub fn stat_code(&self) -> u8 {
        match self {
            Self::Normal => 0,
            Self::Unknown => 1,
        }
    }
}

/// A single token candidate rendered into source-CSV-like debug fields.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DebugCsvRow {
    source: TokenCandidateSource,
    surface: String,
    left_context_id: u16,
    right_context_id: u16,
    part_of_speech_id: u16,
    word_cost: i16,
    compound: u32,
    char_type: usize,
    category_name: String,
    length: usize,
    rlength: usize,
    surface_byte_start: usize,
    trie_value: u32,
    feature: String,
    feature_fields: Vec<String>,
}

impl DebugCsvRow {
    pub fn source(&self) -> TokenCandidateSource {
        self.source
    }

    pub fn surface(&self) -> &str {
        &self.surface
    }

    pub fn left_context_id(&self) -> u16 {
        self.left_context_id
    }

    pub fn right_context_id(&self) -> u16 {
        self.right_context_id
    }

    pub fn part_of_speech_id(&self) -> u16 {
        self.part_of_speech_id
    }

    pub fn word_cost(&self) -> i16 {
        self.word_cost
    }

    pub fn compound(&self) -> u32 {
        self.compound
    }

    pub fn char_type(&self) -> usize {
        self.char_type
    }

    pub fn category_name(&self) -> &str {
        &self.category_name
    }

    pub fn length(&self) -> usize {
        self.length
    }

    pub fn rlength(&self) -> usize {
        self.rlength
    }

    pub fn surface_byte_start(&self) -> usize {
        self.surface_byte_start
    }

    pub fn trie_value(&self) -> u32 {
        self.trie_value
    }

    pub fn feature(&self) -> &str {
        &self.feature
    }

    pub fn feature_fields(&self) -> &[String] {
        &self.feature_fields
    }

    fn to_csv_record(&self, feature_column_count: usize) -> Vec<String> {
        let mut record = Vec::with_capacity(15 + feature_column_count);
        record.push(self.surface.clone());
        record.push(self.left_context_id.to_string());
        record.push(self.right_context_id.to_string());
        record.push(self.word_cost.to_string());

        for index in 0..feature_column_count {
            record.push(self.feature_fields.get(index).cloned().unwrap_or_default());
        }

        record.push(self.part_of_speech_id.to_string());
        record.push(self.char_type.to_string());
        record.push(self.category_name.clone());
        record.push(self.source.as_str().to_owned());
        record.push(self.source.stat_label().to_owned());
        record.push(self.source.stat_code().to_string());
        record.push(self.length.to_string());
        record.push(self.rlength.to_string());
        record.push(self.surface_byte_start.to_string());
        record.push(self.trie_value.to_string());
        record.push(self.compound.to_string());
        record.push(self.feature.clone());
        record
    }
}

/// Resolver that flattens normal and unknown decoder output into debug CSV rows.
#[derive(Debug)]
pub struct DebugCsvResolver {
    normal_decoder: NormalWordDecoder,
    unknown_decoder: UnknownWordDecoder,
}

impl DebugCsvResolver {
    pub fn open(root: impl AsRef<Path>) -> Result<Self, DebugCsvResolverError> {
        Ok(Self {
            normal_decoder: NormalWordDecoder::open(root.as_ref())?,
            unknown_decoder: UnknownWordDecoder::open(root.as_ref())?,
        })
    }

    pub fn normal_decoder(&self) -> &NormalWordDecoder {
        &self.normal_decoder
    }

    pub fn unknown_decoder(&self) -> &UnknownWordDecoder {
        &self.unknown_decoder
    }

    pub fn lookup_rows(&self, input: &str) -> Result<Vec<DebugCsvRow>, DebugCsvResolverError> {
        let normal_candidates = self.normal_decoder.lookup(input)?;
        let unknown_candidates = self
            .unknown_decoder
            .lookup_candidates(input, !normal_candidates.is_empty())?;
        let system_dictionary = self.normal_decoder.system_dictionary()?;
        let unknown_dictionary = self.unknown_decoder.resources().unknown_dictionary()?;

        let mut rows = Vec::new();
        for candidate in &unknown_candidates {
            self.push_unknown_rows(&mut rows, input, &unknown_dictionary, candidate)?;
        }
        for candidate in &normal_candidates {
            self.push_normal_rows(&mut rows, input, &system_dictionary, candidate)?;
        }

        Ok(rows)
    }

    pub fn render_lookup_csv(&self, input: &str) -> Result<String, DebugCsvResolverError> {
        let rows = self.lookup_rows(input)?;
        Ok(render_debug_csv_rows(&rows))
    }

    fn push_unknown_rows(
        &self,
        rows: &mut Vec<DebugCsvRow>,
        input: &str,
        dictionary: &DictionaryView<'_>,
        candidate: &UnknownWordLookup<'_>,
    ) -> Result<(), DebugCsvResolverError> {
        for token in candidate.tokens().iter().rev() {
            rows.push(Self::build_row(
                TokenCandidateSource::Unknown,
                input,
                candidate.surface_byte_start(),
                candidate.byte_len(),
                candidate.consumed_byte_len(),
                candidate.category_name(),
                candidate.default_type(),
                candidate.trie_value().raw(),
                token,
                dictionary.feature_for_token(token)?,
            )?);
        }

        Ok(())
    }

    fn push_normal_rows(
        &self,
        rows: &mut Vec<DebugCsvRow>,
        input: &str,
        dictionary: &DictionaryView<'_>,
        candidate: &NormalWordCandidate<'_>,
    ) -> Result<(), DebugCsvResolverError> {
        for token in candidate.tokens().iter().rev() {
            rows.push(Self::build_row(
                TokenCandidateSource::Normal,
                input,
                candidate.surface_byte_start(),
                candidate.byte_len(),
                candidate.consumed_byte_len(),
                candidate.category_name(),
                candidate.default_type(),
                candidate.trie_value().raw(),
                token,
                dictionary.feature_for_token(token)?,
            )?);
        }

        Ok(())
    }

    fn build_row(
        source: TokenCandidateSource,
        input: &str,
        surface_byte_start: usize,
        byte_len: usize,
        consumed_byte_len: usize,
        category_name: &str,
        char_type: usize,
        trie_value: u32,
        token: &RawToken,
        feature: &str,
    ) -> Result<DebugCsvRow, DebugCsvResolverError> {
        let surface_end = surface_byte_start.checked_add(byte_len).ok_or(
            DebugCsvResolverError::InvalidSurfaceSpan {
                start: surface_byte_start,
                end: usize::MAX,
                input_len: input.len(),
            },
        )?;
        let surface = input.get(surface_byte_start..surface_end).ok_or(
            DebugCsvResolverError::InvalidSurfaceSpan {
                start: surface_byte_start,
                end: surface_end,
                input_len: input.len(),
            },
        )?;
        let feature_fields = feature.split(',').map(str::to_owned).collect();

        Ok(DebugCsvRow {
            source,
            surface: surface.to_owned(),
            left_context_id: token.left_context_id(),
            right_context_id: token.right_context_id(),
            part_of_speech_id: token.part_of_speech_id(),
            word_cost: token.word_cost(),
            compound: token.compound(),
            char_type,
            category_name: category_name.to_owned(),
            length: byte_len,
            rlength: consumed_byte_len,
            surface_byte_start,
            trie_value,
            feature: feature.to_owned(),
            feature_fields,
        })
    }
}

/// Renders resolved candidates into a CSV string with an ipadic-like leading layout.
pub fn render_debug_csv_rows(rows: &[DebugCsvRow]) -> String {
    let feature_column_count = rows
        .iter()
        .map(|row| row.feature_fields().len())
        .max()
        .unwrap_or(0)
        .max(DEFAULT_DEBUG_FEATURE_FIELD_NAMES.len());

    let mut records = Vec::with_capacity(rows.len() + 1);
    records.push(csv_header(feature_column_count));
    for row in rows {
        records.push(row.to_csv_record(feature_column_count));
    }

    let mut output = String::new();
    for record in records {
        write_csv_record(&mut output, &record);
    }
    output
}

fn csv_header(feature_column_count: usize) -> Vec<String> {
    let mut header = Vec::with_capacity(15 + feature_column_count);
    header.push("surface".to_owned());
    header.push("left_context_id".to_owned());
    header.push("right_context_id".to_owned());
    header.push("word_cost".to_owned());
    for index in 0..feature_column_count {
        header.push(debug_feature_field_name(index));
    }
    header.push("part_of_speech_id".to_owned());
    header.push("char_type".to_owned());
    header.push("category_name".to_owned());
    header.push("source".to_owned());
    header.push("stat".to_owned());
    header.push("stat_code".to_owned());
    header.push("length".to_owned());
    header.push("rlength".to_owned());
    header.push("surface_byte_start".to_owned());
    header.push("trie_value".to_owned());
    header.push("compound".to_owned());
    header.push("raw_feature".to_owned());
    header
}

fn debug_feature_field_name(index: usize) -> String {
    DEFAULT_DEBUG_FEATURE_FIELD_NAMES
        .get(index)
        .map(|name| (*name).to_owned())
        .unwrap_or_else(|| format!("feature_{index}"))
}

fn write_csv_record(output: &mut String, record: &[String]) {
    for (index, field) in record.iter().enumerate() {
        if index != 0 {
            output.push(',');
        }
        write_csv_field(output, field);
    }
    output.push('\n');
}

fn write_csv_field(output: &mut String, field: &str) {
    if field.contains([',', '"', '\n']) {
        output.push('"');
        for character in field.chars() {
            if character == '"' {
                output.push('"');
            }
            output.push(character);
        }
        output.push('"');
        return;
    }

    output.push_str(field);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_and_renders_checked_in_lookup_when_available() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("mecab-dicts")
            .join("unidic-novel-v202512");
        if !root.exists() {
            return;
        }

        let resolver = DebugCsvResolver::open(&root)
            .expect("debug csv resolver should open checked-in resources");
        let rows = resolver.lookup_rows(" の").expect("lookup should succeed");
        let row = rows
            .iter()
            .find(|row| row.source() == TokenCandidateSource::Normal)
            .expect("'の' should have at least one normal candidate");

        assert_eq!(row.surface(), "の");
        assert_eq!(row.source(), TokenCandidateSource::Normal);
        assert!(!row.feature_fields().is_empty());

        let csv = resolver
            .render_lookup_csv(" の")
            .expect("csv rendering should succeed");
        assert!(
            csv.starts_with(
                "surface,left_context_id,right_context_id,word_cost,pos1,pos2,pos3,pos4"
            )
        );
        assert!(csv.contains("MECAB_NOR_NODE"));
        assert!(csv.contains("\nの,"));
    }
}
