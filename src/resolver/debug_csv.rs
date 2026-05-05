use std::{
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
    str,
};

use thiserror::Error;

use crate::decoder::darts::{DartsSearchError, RawDartsUnit};
use crate::decoder::dic::{DictionaryParseError, DictionaryTrieValue, DictionaryView, RawToken};
use crate::decoder::normal::{NormalWordCandidate, NormalWordDecodeError, NormalWordDecoder};
use crate::decoder::resource::DictionaryResourceError;
use crate::decoder::unknown::{UnknownWordDecodeError, UnknownWordDecoder, UnknownWordLookup};

const FEATURE_DEF_FILE_NAME: &str = "feature.def";

/// Default header names used when a dictionary does not ship feature column names.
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

/// Resolved feature-column header names for CSV debug output.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct DebugCsvHeader {
    feature_field_names: Vec<String>,
}

impl DebugCsvHeader {
    pub fn load(root: impl AsRef<Path>) -> Result<Self, DebugCsvResolverError> {
        let path = root.as_ref().join(FEATURE_DEF_FILE_NAME);
        if !path.exists() {
            return Ok(Self::default());
        }

        let contents = fs::read_to_string(&path).map_err(|source| {
            DebugCsvResolverError::FeatureDefinitionIo {
                path: path.clone(),
                source,
            }
        })?;
        Self::parse(&path, &contents)
    }

    pub fn parse(path: &Path, contents: &str) -> Result<Self, DebugCsvResolverError> {
        let mut feature_field_names = Vec::new();

        for (line_index, raw_line) in contents.lines().enumerate() {
            let line = raw_line.trim_start();
            let Some(rest) = line.strip_prefix('#') else {
                continue;
            };
            let rest = rest.trim_start();
            let Some(rest) = rest.strip_prefix("F[") else {
                continue;
            };
            let Some((index_text, name_text)) = rest.split_once("]:") else {
                return Err(DebugCsvResolverError::InvalidFeatureHeaderLine {
                    path: path.to_path_buf(),
                    line_number: line_index + 1,
                    line: raw_line.to_owned(),
                });
            };
            let index = index_text.parse::<usize>().map_err(|_| {
                DebugCsvResolverError::InvalidFeatureHeaderLine {
                    path: path.to_path_buf(),
                    line_number: line_index + 1,
                    line: raw_line.to_owned(),
                }
            })?;
            let name = name_text.trim();
            if name.is_empty() {
                return Err(DebugCsvResolverError::InvalidFeatureHeaderLine {
                    path: path.to_path_buf(),
                    line_number: line_index + 1,
                    line: raw_line.to_owned(),
                });
            }

            if feature_field_names.len() <= index {
                feature_field_names.resize(index + 1, String::new());
            }
            feature_field_names[index] = name.to_owned();
        }

        Ok(Self {
            feature_field_names,
        })
    }

    pub fn feature_field_names(&self) -> &[String] {
        &self.feature_field_names
    }

    pub fn feature_column_count(&self, observed_count: usize) -> usize {
        let base_count = if self.feature_field_names.is_empty() {
            DEFAULT_DEBUG_FEATURE_FIELD_NAMES.len()
        } else {
            self.feature_field_names.len()
        };
        observed_count.max(base_count)
    }

    pub fn feature_field_name(&self, index: usize) -> String {
        if let Some(name) = self.feature_field_names.get(index)
            && !name.is_empty()
        {
            return name.clone();
        }

        if self.feature_field_names.is_empty()
            && let Some(name) = DEFAULT_DEBUG_FEATURE_FIELD_NAMES.get(index)
        {
            return (*name).to_owned();
        }

        format!("feature_{index}")
    }
}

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
    #[error(transparent)]
    Darts(#[from] DartsSearchError),
    #[error("failed to read {path}: {source}")]
    FeatureDefinitionIo {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error("invalid feature.def header line {line_number} in {path}: {line}")]
    InvalidFeatureHeaderLine {
        path: PathBuf,
        line_number: usize,
        line: String,
    },
    #[error("invalid UTF-8 in trie key bytes: {source}")]
    InvalidTrieKeyUtf8 {
        #[source]
        source: str::Utf8Error,
    },
    #[error("failed to write CSV output: {source}")]
    Io {
        #[source]
        source: io::Error,
    },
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

/// Which compiled dictionaries should be emitted when dumping CSV rows.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DebugDictionaryCsvTarget {
    System,
    Unknown,
    Both,
}

impl DebugDictionaryCsvTarget {
    pub fn includes_system(&self) -> bool {
        matches!(self, Self::System | Self::Both)
    }

    pub fn includes_unknown(&self) -> bool {
        matches!(self, Self::Unknown | Self::Both)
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
    root: PathBuf,
    header: DebugCsvHeader,
    normal_decoder: NormalWordDecoder,
    unknown_decoder: UnknownWordDecoder,
}

impl DebugCsvResolver {
    pub fn open(root: impl AsRef<Path>) -> Result<Self, DebugCsvResolverError> {
        let root = root.as_ref().to_path_buf();
        Ok(Self {
            header: DebugCsvHeader::load(&root)?,
            normal_decoder: NormalWordDecoder::open(&root)?,
            unknown_decoder: UnknownWordDecoder::open(&root)?,
            root,
        })
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn header(&self) -> &DebugCsvHeader {
        &self.header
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
        Ok(render_debug_csv_rows_with_header(&rows, &self.header))
    }

    pub fn write_dictionary_csv<W: Write>(
        &self,
        writer: &mut W,
        target: DebugDictionaryCsvTarget,
    ) -> Result<(), DebugCsvResolverError> {
        self.write_dictionary_csv_with_limit(writer, target, None)
    }

    fn write_dictionary_csv_with_limit<W: Write>(
        &self,
        writer: &mut W,
        target: DebugDictionaryCsvTarget,
        limit: Option<usize>,
    ) -> Result<(), DebugCsvResolverError> {
        let feature_column_count = self.dictionary_feature_column_count(target)?;
        let header = dictionary_csv_header(&self.header, feature_column_count);
        write_csv_record_io(writer, &header)?;

        let mut remaining = limit;
        if target.includes_system() {
            let dictionary = self.normal_decoder.system_dictionary()?;
            self.write_dictionary_rows(
                writer,
                &dictionary,
                "system",
                feature_column_count,
                &mut remaining,
            )?;
        }
        if target.includes_unknown() {
            let dictionary = self.unknown_decoder.resources().unknown_dictionary()?;
            self.write_dictionary_rows(
                writer,
                &dictionary,
                "unknown",
                feature_column_count,
                &mut remaining,
            )?;
        }

        Ok(())
    }

    fn dictionary_feature_column_count(
        &self,
        target: DebugDictionaryCsvTarget,
    ) -> Result<usize, DebugCsvResolverError> {
        let mut observed_count = 0;

        if target.includes_system() {
            let dictionary = self.normal_decoder.system_dictionary()?;
            observed_count = observed_count.max(max_feature_fields_in_dictionary(&dictionary)?);
        }
        if target.includes_unknown() {
            let dictionary = self.unknown_decoder.resources().unknown_dictionary()?;
            observed_count = observed_count.max(max_feature_fields_in_dictionary(&dictionary)?);
        }

        Ok(self.header.feature_column_count(observed_count))
    }

    fn write_dictionary_rows<W: Write>(
        &self,
        writer: &mut W,
        dictionary: &DictionaryView<'_>,
        dictionary_kind: &str,
        feature_column_count: usize,
        remaining: &mut Option<usize>,
    ) -> Result<(), DebugCsvResolverError> {
        visit_dictionary_entries(dictionary, |surface, trie_value, tokens| {
            for (ordinal, token) in tokens.iter().enumerate() {
                if remaining.is_some_and(|count| count == 0) {
                    return Ok(());
                }

                let feature = dictionary.feature_for_token(token)?;
                let feature_fields: Vec<&str> = feature.split(',').collect();
                let mut record = Vec::with_capacity(11 + feature_column_count);
                record.push(surface.to_owned());
                record.push(token.left_context_id().to_string());
                record.push(token.right_context_id().to_string());
                record.push(token.word_cost().to_string());
                for index in 0..feature_column_count {
                    record.push(feature_fields.get(index).copied().unwrap_or("").to_owned());
                }
                record.push(token.part_of_speech_id().to_string());
                record.push(dictionary_kind.to_owned());
                record.push(trie_value.raw().to_string());
                record.push(trie_value.token_start().to_string());
                record.push(trie_value.token_count().to_string());
                record.push(ordinal.to_string());
                record.push(token.compound().to_string());
                record.push(feature.to_owned());
                write_csv_record_io(writer, &record)?;

                if let Some(count) = remaining.as_mut() {
                    *count = count.saturating_sub(1);
                }
            }

            Ok(())
        })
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

    #[allow(clippy::too_many_arguments)] // Keeping the row fields explicit avoids a broader refactor in vendored code.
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

/// Renders resolved candidates into a CSV string with default header naming.
pub fn render_debug_csv_rows(rows: &[DebugCsvRow]) -> String {
    render_debug_csv_rows_with_header(rows, &DebugCsvHeader::default())
}

/// Renders resolved candidates into a CSV string with dictionary-specific header naming.
pub fn render_debug_csv_rows_with_header(rows: &[DebugCsvRow], header: &DebugCsvHeader) -> String {
    let feature_column_count = header.feature_column_count(
        rows.iter()
            .map(|row| row.feature_fields().len())
            .max()
            .unwrap_or(0),
    );

    let mut records = Vec::with_capacity(rows.len() + 1);
    records.push(lookup_csv_header(header, feature_column_count));
    for row in rows {
        records.push(row.to_csv_record(feature_column_count));
    }

    let mut output = String::new();
    for record in records {
        write_csv_record_string(&mut output, &record);
    }
    output
}

#[derive(Debug)]
struct DartsTransitionIndex {
    offsets: Vec<usize>,
    child_indices: Vec<u32>,
}

impl DartsTransitionIndex {
    fn build(units: &[RawDartsUnit]) -> Self {
        let mut counts = vec![0_usize; units.len()];
        for (index, unit) in units.iter().enumerate().skip(1) {
            let parent = unit.check() as usize;
            if is_transition_child(parent, index, units.len()) {
                counts[parent] += 1;
            }
        }

        let mut offsets = vec![0_usize; units.len() + 1];
        for index in 0..units.len() {
            offsets[index + 1] = offsets[index] + counts[index];
        }

        let mut child_indices = vec![0_u32; offsets[units.len()]];
        let mut next_offsets = offsets[..units.len()].to_vec();
        for (index, unit) in units.iter().enumerate().skip(1) {
            let parent = unit.check() as usize;
            if is_transition_child(parent, index, units.len()) {
                let slot = next_offsets[parent];
                child_indices[slot] = index as u32;
                next_offsets[parent] += 1;
            }
        }

        Self {
            offsets,
            child_indices,
        }
    }

    fn children(&self, parent: usize) -> &[u32] {
        let start = self.offsets[parent];
        let end = self.offsets[parent + 1];
        &self.child_indices[start..end]
    }
}

fn is_transition_child(parent: usize, index: usize, unit_count: usize) -> bool {
    parent < unit_count && index > parent && index - parent <= 256
}

fn visit_dictionary_entries(
    dictionary: &DictionaryView<'_>,
    mut visitor: impl FnMut(&str, DictionaryTrieValue, &[RawToken]) -> Result<(), DebugCsvResolverError>,
) -> Result<(), DebugCsvResolverError> {
    let trie = dictionary.trie();
    let units = trie.units();
    if units.is_empty() {
        return Ok(());
    }

    let transitions = DartsTransitionIndex::build(units);
    let root_base = darts_base_index(units[0].base())?;
    let mut key = Vec::new();
    visit_dictionary_node(
        dictionary,
        units,
        &transitions,
        root_base,
        &mut key,
        &mut visitor,
    )
}

fn visit_dictionary_node(
    dictionary: &DictionaryView<'_>,
    units: &[RawDartsUnit],
    transitions: &DartsTransitionIndex,
    base_index: usize,
    key: &mut Vec<u8>,
    visitor: &mut impl FnMut(
        &str,
        DictionaryTrieValue,
        &[RawToken],
    ) -> Result<(), DebugCsvResolverError>,
) -> Result<(), DebugCsvResolverError> {
    if let Some(raw_value) = terminal_trie_value(units, base_index) {
        let trie_value = dictionary.decode_trie_value(raw_value)?;
        let tokens = dictionary.tokens_for_decoded_trie_value(trie_value)?;
        let surface = str::from_utf8(key)
            .map_err(|source| DebugCsvResolverError::InvalidTrieKeyUtf8 { source })?;
        visitor(surface, trie_value, tokens)?;
    }

    for &child_index in transitions.children(base_index) {
        let child_index = child_index as usize;
        let label = (child_index - base_index - 1) as u8;
        key.push(label);
        let child_base = darts_base_index(units[child_index].base())?;
        visit_dictionary_node(dictionary, units, transitions, child_base, key, visitor)?;
        key.pop();
    }

    Ok(())
}

fn terminal_trie_value(units: &[RawDartsUnit], base_index: usize) -> Option<u32> {
    let unit = units.get(base_index)?;
    if unit.check() == base_index as u32 && unit.base() < 0 {
        return Some((-unit.base() - 1) as u32);
    }

    None
}

fn darts_base_index(base: i32) -> Result<usize, DartsSearchError> {
    usize::try_from(base).map_err(|_| DartsSearchError::InvalidBaseValue { base })
}

fn max_feature_fields_in_dictionary(
    dictionary: &DictionaryView<'_>,
) -> Result<usize, DebugCsvResolverError> {
    let mut max_fields = 0;
    for token in dictionary.tokens() {
        let feature = dictionary.feature_for_token(token)?;
        max_fields = max_fields.max(feature.split(',').count());
    }
    Ok(max_fields)
}

fn lookup_csv_header(header: &DebugCsvHeader, feature_column_count: usize) -> Vec<String> {
    let mut record = Vec::with_capacity(15 + feature_column_count);
    record.push("surface".to_owned());
    record.push("left_context_id".to_owned());
    record.push("right_context_id".to_owned());
    record.push("word_cost".to_owned());
    for index in 0..feature_column_count {
        record.push(header.feature_field_name(index));
    }
    record.push("part_of_speech_id".to_owned());
    record.push("char_type".to_owned());
    record.push("category_name".to_owned());
    record.push("source".to_owned());
    record.push("stat".to_owned());
    record.push("stat_code".to_owned());
    record.push("length".to_owned());
    record.push("rlength".to_owned());
    record.push("surface_byte_start".to_owned());
    record.push("trie_value".to_owned());
    record.push("compound".to_owned());
    record.push("raw_feature".to_owned());
    record
}

fn dictionary_csv_header(header: &DebugCsvHeader, feature_column_count: usize) -> Vec<String> {
    let mut record = Vec::with_capacity(9 + feature_column_count);
    record.push("surface".to_owned());
    record.push("left_context_id".to_owned());
    record.push("right_context_id".to_owned());
    record.push("word_cost".to_owned());
    for index in 0..feature_column_count {
        record.push(header.feature_field_name(index));
    }
    record.push("part_of_speech_id".to_owned());
    record.push("dictionary_kind".to_owned());
    record.push("trie_value".to_owned());
    record.push("token_start".to_owned());
    record.push("token_count".to_owned());
    record.push("token_ordinal".to_owned());
    record.push("compound".to_owned());
    record.push("raw_feature".to_owned());
    record
}

fn write_csv_record_string(output: &mut String, record: &[String]) {
    for (index, field) in record.iter().enumerate() {
        if index != 0 {
            output.push(',');
        }
        write_csv_field_string(output, field);
    }
    output.push('\n');
}

fn write_csv_record_io<W: Write>(
    writer: &mut W,
    record: &[String],
) -> Result<(), DebugCsvResolverError> {
    let mut buffer = String::new();
    write_csv_record_string(&mut buffer, record);
    writer
        .write_all(buffer.as_bytes())
        .map_err(|source| DebugCsvResolverError::Io { source })
}

fn write_csv_field_string(output: &mut String, field: &str) {
    if field.contains(',') || field.contains('"') || field.contains('\n') {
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
    fn parses_feature_headers_from_feature_def() {
        let header = DebugCsvHeader::parse(
            Path::new("feature.def"),
            "# F[0]: pos1\n# F[1]: pos2\n# L[0]: ignored\n# F[4]: cType\n",
        )
        .expect("feature.def header comments should parse");

        assert_eq!(header.feature_field_names()[0], "pos1");
        assert_eq!(header.feature_field_names()[1], "pos2");
        assert_eq!(header.feature_field_name(4), "cType");
        assert_eq!(header.feature_field_name(2), "feature_2");
    }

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
        assert_eq!(resolver.header().feature_field_name(4), "cType");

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

    #[test]
    fn writes_unknown_dictionary_csv_when_available() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("mecab-dicts")
            .join("unidic-novel-v202512");
        if !root.exists() {
            return;
        }

        let resolver = DebugCsvResolver::open(&root)
            .expect("debug csv resolver should open checked-in resources");
        let mut output = Vec::new();
        resolver
            .write_dictionary_csv_with_limit(
                &mut output,
                DebugDictionaryCsvTarget::Unknown,
                Some(5),
            )
            .expect("unknown dictionary csv should render");
        let csv = String::from_utf8(output).expect("csv output should be utf-8");

        assert!(
            csv.starts_with(
                "surface,left_context_id,right_context_id,word_cost,pos1,pos2,pos3,pos4"
            )
        );
        assert!(csv.contains(",unknown,"));
        assert!(csv.contains("\nALPHA,"));
    }
}
