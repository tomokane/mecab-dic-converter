use std::{
    fmt::Write as _,
    io::{self, Write},
    path::{Path, PathBuf},
};

use thiserror::Error;

use crate::decoder::char_property::{
    CHAR_INFO_TABLE_LEN, CHAR_PROPERTY_FILE_NAME, CharPropertyFile, CharPropertyParseError,
    CharPropertyView, DecodedCharInfo,
};

/// Errors raised while reconstructing `char.def` text from `char.bin`.
#[derive(Debug, Error)]
pub enum CharDefExportError {
    #[error(transparent)]
    CharProperty(#[from] CharPropertyParseError),
    #[error(
        "category index {default_type} is out of bounds for {category_count} categories at codepoint {codepoint:#06x}"
    )]
    InvalidDefaultType {
        codepoint: u16,
        default_type: usize,
        category_count: usize,
    },
    #[error(
        "type_bits for codepoint {codepoint:#06x} do not include its default_type {default_type}"
    )]
    MissingDefaultTypeBit { codepoint: u16, default_type: usize },
    #[error(
        "category {category_name} (default_type {default_type}) never appears as a default_type in char.bin"
    )]
    MissingCategoryDefinition {
        category_name: String,
        default_type: usize,
    },
    #[error(
        "category {category_name} (default_type {default_type}) has inconsistent invoke/group/length values in char.bin"
    )]
    InconsistentCategoryDefinition {
        category_name: String,
        default_type: usize,
        first: CharCategoryAttributes,
        actual: CharCategoryAttributes,
        codepoint: u16,
    },
    #[error("failed to write char.def output: {source}")]
    Io {
        #[source]
        source: io::Error,
    },
}

/// Invoke/group/length triple attached to a char category definition.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CharCategoryAttributes {
    invoke: bool,
    group: bool,
    length: u8,
}

impl CharCategoryAttributes {
    pub fn invoke(&self) -> bool {
        self.invoke
    }

    pub fn group(&self) -> bool {
        self.group
    }

    pub fn length(&self) -> u8 {
        self.length
    }
}

/// Reconstructed `CATEGORY_NAME INVOKE GROUP LENGTH` entry.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CharCategoryDefinition {
    default_type: usize,
    name: String,
    attributes: CharCategoryAttributes,
}

impl CharCategoryDefinition {
    pub fn default_type(&self) -> usize {
        self.default_type
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn attributes(&self) -> CharCategoryAttributes {
        self.attributes
    }
}

/// Reconstructed codepoint-to-category mapping range from `char.bin`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CharRangeMapping {
    start: u16,
    end: u16,
    categories: Vec<String>,
}

impl CharRangeMapping {
    pub fn start(&self) -> u16 {
        self.start
    }

    pub fn end(&self) -> u16 {
        self.end
    }

    pub fn categories(&self) -> &[String] {
        &self.categories
    }
}

/// Reconstructed `char.def` contents derived from compiled `char.bin`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CharDefDocument {
    category_definitions: Vec<CharCategoryDefinition>,
    range_mappings: Vec<CharRangeMapping>,
}

impl CharDefDocument {
    pub fn category_definitions(&self) -> &[CharCategoryDefinition] {
        &self.category_definitions
    }

    pub fn range_mappings(&self) -> &[CharRangeMapping] {
        &self.range_mappings
    }
}

/// Resolver that reconstructs a `char.def`-equivalent text view from compiled `char.bin`.
#[derive(Debug)]
pub struct CharDefResolver {
    char_property_path: PathBuf,
    char_property_file: CharPropertyFile,
}

impl CharDefResolver {
    pub fn open(root: impl AsRef<Path>) -> Result<Self, CharDefExportError> {
        let char_property_path = root.as_ref().join(CHAR_PROPERTY_FILE_NAME);
        let char_property_file = CharPropertyFile::open(&char_property_path)?;
        Ok(Self {
            char_property_path,
            char_property_file,
        })
    }

    pub fn char_property_path(&self) -> &Path {
        &self.char_property_path
    }

    pub fn resolve(&self) -> Result<CharDefDocument, CharDefExportError> {
        build_char_def_document(self.char_property_file.parse()?)
    }

    pub fn render_char_def(&self) -> Result<String, CharDefExportError> {
        let document = self.resolve()?;
        Ok(render_char_def_document(&document))
    }

    pub fn write_char_def<W: Write>(&self, writer: &mut W) -> Result<(), CharDefExportError> {
        let document = self.resolve()?;
        write_char_def_document(writer, &document)
    }
}

pub fn build_char_def_document(
    view: CharPropertyView<'_>,
) -> Result<CharDefDocument, CharDefExportError> {
    let category_names = collect_category_names(&view)?;
    let category_definitions = collect_category_definitions(&view, &category_names)?;
    let range_mappings = collect_range_mappings(&view, &category_names)?;

    Ok(CharDefDocument {
        category_definitions,
        range_mappings,
    })
}

pub fn render_char_def_document(document: &CharDefDocument) -> String {
    let mut output = String::new();
    output.push_str("# Reconstructed from compiled char.bin\n");
    output.push_str("# CATEGORY_NAME INVOKE GROUP LENGTH\n\n");

    for definition in document.category_definitions() {
        let _ = writeln!(
            output,
            "{}\t{}\t{}\t{}",
            definition.name(),
            u8::from(definition.attributes().invoke()),
            u8::from(definition.attributes().group()),
            definition.attributes().length(),
        );
    }

    output.push('\n');
    output.push_str("# CODEPOINT TO CATEGORY MAPPING\n\n");
    for mapping in document.range_mappings() {
        if mapping.start() == mapping.end() {
            let _ = write!(output, "0x{:04X}", mapping.start());
        } else {
            let _ = write!(output, "0x{:04X}..0x{:04X}", mapping.start(), mapping.end());
        }
        for category in mapping.categories() {
            let _ = write!(output, "\t{category}");
        }
        output.push('\n');
    }

    output
}

pub fn write_char_def_document<W: Write>(
    writer: &mut W,
    document: &CharDefDocument,
) -> Result<(), CharDefExportError> {
    writer
        .write_all(render_char_def_document(document).as_bytes())
        .map_err(|source| CharDefExportError::Io { source })
}

fn collect_category_names(view: &CharPropertyView<'_>) -> Result<Vec<String>, CharDefExportError> {
    let mut category_names = Vec::with_capacity(view.category_count());
    for index in 0..view.category_count() {
        category_names.push(view.category_name(index)?.to_owned());
    }
    Ok(category_names)
}

fn collect_category_definitions(
    view: &CharPropertyView<'_>,
    category_names: &[String],
) -> Result<Vec<CharCategoryDefinition>, CharDefExportError> {
    let mut definitions = vec![None; category_names.len()];

    for codepoint in 0..CHAR_INFO_TABLE_LEN {
        let info = view.char_info_for_codepoint(codepoint as u32)?;
        let default_type = usize::from(info.default_type());
        if default_type >= category_names.len() {
            return Err(CharDefExportError::InvalidDefaultType {
                codepoint: codepoint as u16,
                default_type,
                category_count: category_names.len(),
            });
        }

        let attributes = CharCategoryAttributes {
            invoke: info.invoke(),
            group: info.group(),
            length: info.length(),
        };
        match definitions[default_type] {
            None => {
                definitions[default_type] = Some(CharCategoryDefinition {
                    default_type,
                    name: category_names[default_type].clone(),
                    attributes,
                });
            }
            Some(ref existing) if existing.attributes() == attributes => {}
            Some(ref existing) => {
                return Err(CharDefExportError::InconsistentCategoryDefinition {
                    category_name: existing.name().to_owned(),
                    default_type,
                    first: existing.attributes(),
                    actual: attributes,
                    codepoint: codepoint as u16,
                });
            }
        }
    }

    definitions
        .into_iter()
        .enumerate()
        .map(|(default_type, definition)| {
            definition.ok_or_else(|| CharDefExportError::MissingCategoryDefinition {
                category_name: category_names[default_type].clone(),
                default_type,
            })
        })
        .collect()
}

fn collect_range_mappings(
    view: &CharPropertyView<'_>,
    category_names: &[String],
) -> Result<Vec<CharRangeMapping>, CharDefExportError> {
    let mut mappings = Vec::new();
    let mut range_start = 0u16;
    let mut current = view.char_info_for_codepoint(0)?;

    for codepoint in 1..CHAR_INFO_TABLE_LEN {
        let info = view.char_info_for_codepoint(codepoint as u32)?;
        if info.raw() != current.raw() {
            mappings.push(build_range_mapping(
                range_start,
                (codepoint - 1) as u16,
                current,
                category_names,
            )?);
            range_start = codepoint as u16;
            current = info;
        }
    }

    mappings.push(build_range_mapping(
        range_start,
        (CHAR_INFO_TABLE_LEN - 1) as u16,
        current,
        category_names,
    )?);

    Ok(mappings)
}

fn build_range_mapping(
    start: u16,
    end: u16,
    info: DecodedCharInfo,
    category_names: &[String],
) -> Result<CharRangeMapping, CharDefExportError> {
    let default_type = usize::from(info.default_type());
    if default_type >= category_names.len() {
        return Err(CharDefExportError::InvalidDefaultType {
            codepoint: start,
            default_type,
            category_count: category_names.len(),
        });
    }

    let default_type_bit = 1u32 << default_type;
    if (info.type_bits() & default_type_bit) == 0 {
        return Err(CharDefExportError::MissingDefaultTypeBit {
            codepoint: start,
            default_type,
        });
    }

    let mut categories = Vec::new();
    categories.push(category_names[default_type].clone());
    for (index, category_name) in category_names.iter().enumerate() {
        if index == default_type {
            continue;
        }
        let bit = 1u32 << index;
        if (info.type_bits() & bit) != 0 {
            categories.push(category_name.clone());
        }
    }

    Ok(CharRangeMapping {
        start,
        end,
        categories,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn encode_char_info(
        default_type: u8,
        length: u8,
        group: bool,
        invoke: bool,
        type_indexes: &[u8],
    ) -> u32 {
        let mut type_bits = 0u32;
        for index in type_indexes {
            type_bits |= 1u32 << u32::from(*index);
        }

        type_bits
            | (u32::from(default_type) << 18)
            | (u32::from(length) << 26)
            | (u32::from(group) << 30)
            | (u32::from(invoke) << 31)
    }

    fn build_char_property_bytes(category_names: &[&str], default_info: u32) -> Vec<u8> {
        let mut bytes = Vec::new();
        bytes.extend_from_slice(&(category_names.len() as u32).to_le_bytes());

        for category_name in category_names {
            let mut slot = [0u8; 32];
            let name_bytes = category_name.as_bytes();
            slot[..name_bytes.len()].copy_from_slice(name_bytes);
            bytes.extend_from_slice(&slot);
        }

        for _ in 0..CHAR_INFO_TABLE_LEN {
            bytes.extend_from_slice(&default_info.to_le_bytes());
        }

        bytes
    }

    fn set_char_info(bytes: &mut [u8], codepoint: u16, raw: u32, category_count: usize) {
        let info_offset = std::mem::size_of::<u32>() + (category_count * 32);
        let start = info_offset + (usize::from(codepoint) * std::mem::size_of::<u32>());
        bytes[start..start + 4].copy_from_slice(&raw.to_le_bytes());
    }

    #[test]
    fn reconstructs_char_def_document_from_synthetic_char_bin() {
        let default_info = encode_char_info(0, 0, true, false, &[0]);
        let mut bytes = build_char_property_bytes(&["DEFAULT", "SPACE", "ALPHA"], default_info);

        set_char_info(
            &mut bytes,
            0x0020,
            encode_char_info(1, 0, true, false, &[1]),
            3,
        );
        for codepoint in 0x0041..=0x0043 {
            set_char_info(
                &mut bytes,
                codepoint,
                encode_char_info(2, 2, false, true, &[2]),
                3,
            );
        }
        set_char_info(
            &mut bytes,
            0x005F,
            encode_char_info(2, 2, false, true, &[2, 0]),
            3,
        );

        let view = CharPropertyView::parse(&bytes).expect("synthetic char.bin should parse");
        let document = build_char_def_document(view).expect("char.def document should build");
        let rendered = render_char_def_document(&document);

        assert_eq!(document.category_definitions().len(), 3);
        assert_eq!(document.category_definitions()[0].name(), "DEFAULT");
        assert_eq!(document.category_definitions()[1].name(), "SPACE");
        assert_eq!(
            document.category_definitions()[2].attributes().invoke(),
            true
        );
        assert_eq!(
            document.category_definitions()[2].attributes().group(),
            false
        );
        assert_eq!(document.category_definitions()[2].attributes().length(), 2);

        assert!(rendered.contains("DEFAULT\t0\t1\t0\n"));
        assert!(rendered.contains("SPACE\t0\t1\t0\n"));
        assert!(rendered.contains("ALPHA\t1\t0\t2\n"));
        assert!(rendered.contains("0x0020\tSPACE\n"));
        assert!(rendered.contains("0x0041..0x0043\tALPHA\n"));
        assert!(rendered.contains("0x005F\tALPHA\tDEFAULT\n"));
    }

    #[test]
    fn rejects_categories_that_never_appear_as_default_types() {
        let default_info = encode_char_info(0, 0, true, false, &[0]);
        let bytes = build_char_property_bytes(&["DEFAULT", "UNUSED"], default_info);
        let view = CharPropertyView::parse(&bytes).expect("synthetic char.bin should parse");

        let error = build_char_def_document(view).expect_err("unused category should fail");

        assert!(matches!(
            error,
            CharDefExportError::MissingCategoryDefinition {
                category_name,
                default_type: 1,
            } if category_name == "UNUSED"
        ));
    }

    #[test]
    fn reconstructs_checked_in_char_def_when_available() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("mecab-dicts")
            .join("unidic-novel-v202512");
        if !root.exists() {
            return;
        }

        let resolver = CharDefResolver::open(&root).expect("char.def resolver should open");
        let rendered = resolver
            .render_char_def()
            .expect("checked-in char.bin should render");

        assert!(rendered.contains("DEFAULT\t0\t1\t0\n"));
        assert!(rendered.contains("SPACE\t0\t1\t0\n"));
        assert!(rendered.contains("KATAKANA\t1\t1\t3\n"));
        assert!(rendered.contains("NUMERIC\t1\t1\t0\n"));
        assert!(rendered.contains("0x0020\tSPACE\n"));
        assert!(rendered.contains("0x0030..0x0039\tNUMERIC\n"));
        assert!(rendered.contains("0x30FC..0x30FF\tKATAKANA\n"));
    }
}
