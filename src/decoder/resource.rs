use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

use thiserror::Error;

use crate::decoder::dic::{DictionaryFile, DictionaryKind, DictionaryParseError, DictionaryView};

pub const DICRC_FILE_NAME: &str = "dicrc";
pub const SYS_DIC_FILE_NAME: &str = "sys.dic";
pub const UNK_DIC_FILE_NAME: &str = "unk.dic";
pub const DEFAULT_MAX_GROUPING_SIZE: usize = 24;

/// Errors raised while loading dictionary resources around compiled `.dic` files.
#[derive(Debug, Error)]
pub enum DictionaryResourceError {
    #[error("failed to read {path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("invalid dicrc line {line_number}: {line}")]
    InvalidConfigLine { line_number: usize, line: String },
    #[error("invalid dicrc value for {key}: {value}")]
    InvalidConfigValue { key: String, value: String },
    #[error("failed to parse unknown dictionary {path}: {source}")]
    Dictionary {
        path: PathBuf,
        #[source]
        source: DictionaryParseError,
    },
    #[error("unexpected dictionary kind in {path}: expected {expected:?}, got {actual:?}")]
    UnexpectedDictionaryKind {
        path: PathBuf,
        expected: DictionaryKind,
        actual: Option<DictionaryKind>,
    },
}

/// Minimal parsed view of `dicrc` key-value configuration.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct DictionaryConfig {
    entries: BTreeMap<String, String>,
}

impl DictionaryConfig {
    pub fn load(path: impl AsRef<Path>) -> Result<Self, DictionaryResourceError> {
        let path_ref = path.as_ref();
        let contents =
            fs::read_to_string(path_ref).map_err(|source| DictionaryResourceError::Io {
                path: path_ref.to_path_buf(),
                source,
            })?;
        Self::parse_str(&contents)
    }

    pub fn parse_str(contents: &str) -> Result<Self, DictionaryResourceError> {
        let mut entries = BTreeMap::new();

        for (index, line) in contents.lines().enumerate() {
            let trimmed = line.trim_start();
            if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with(';') {
                continue;
            }

            let Some(separator) = line.find('=') else {
                return Err(DictionaryResourceError::InvalidConfigLine {
                    line_number: index + 1,
                    line: line.to_owned(),
                });
            };

            let key = line[..separator].trim_end();
            if key.is_empty() {
                return Err(DictionaryResourceError::InvalidConfigLine {
                    line_number: index + 1,
                    line: line.to_owned(),
                });
            }

            let value = line[separator + 1..].trim_start().to_owned();
            entries.insert(key.to_owned(), value);
        }

        Ok(Self { entries })
    }

    pub fn get(&self, key: &str) -> Option<&str> {
        self.entries.get(key).map(String::as_str)
    }

    pub fn dictionary_charset(&self) -> Option<&str> {
        self.get("dictionary-charset")
    }

    pub fn config_charset(&self) -> Option<&str> {
        self.get("config-charset")
    }

    pub fn bos_feature(&self) -> Option<&str> {
        self.get("bos-feature")
    }

    pub fn unk_feature(&self) -> Option<&str> {
        self.get("unk-feature")
    }

    pub fn max_grouping_size(&self) -> Result<Option<usize>, DictionaryResourceError> {
        self.parse_usize("max-grouping-size")
    }

    fn parse_usize(&self, key: &str) -> Result<Option<usize>, DictionaryResourceError> {
        let Some(value) = self.get(key) else {
            return Ok(None);
        };

        value
            .parse::<usize>()
            .map(Some)
            .map_err(|_| DictionaryResourceError::InvalidConfigValue {
                key: key.to_owned(),
                value: value.to_owned(),
            })
    }
}

/// Minimal loader that connects `dicrc` with the compiled `unk.dic` artifact.
#[derive(Debug)]
pub struct UnknownDictionaryResources {
    root: PathBuf,
    config: DictionaryConfig,
    unknown_dictionary_path: PathBuf,
    unknown_dictionary_file: DictionaryFile,
}

impl UnknownDictionaryResources {
    pub fn open(root: impl AsRef<Path>) -> Result<Self, DictionaryResourceError> {
        let root = root.as_ref().to_path_buf();
        let config = DictionaryConfig::load(root.join(DICRC_FILE_NAME))?;
        let unknown_dictionary_path = root.join(UNK_DIC_FILE_NAME);
        let unknown_dictionary_file =
            DictionaryFile::open(&unknown_dictionary_path).map_err(|source| {
                DictionaryResourceError::Dictionary {
                    path: unknown_dictionary_path.clone(),
                    source,
                }
            })?;

        let resources = Self {
            root,
            config,
            unknown_dictionary_path,
            unknown_dictionary_file,
        };
        resources.unknown_dictionary()?;
        Ok(resources)
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn config(&self) -> &DictionaryConfig {
        &self.config
    }

    pub fn unknown_dictionary_path(&self) -> &Path {
        &self.unknown_dictionary_path
    }

    pub fn dictionary_charset(&self) -> Option<&str> {
        self.config.dictionary_charset()
    }

    pub fn config_charset(&self) -> Option<&str> {
        self.config.config_charset()
    }

    pub fn bos_feature(&self) -> Option<&str> {
        self.config.bos_feature()
    }

    pub fn unk_feature(&self) -> Option<&str> {
        self.config.unk_feature()
    }

    pub fn max_grouping_size(&self) -> Result<Option<usize>, DictionaryResourceError> {
        self.config.max_grouping_size()
    }

    pub fn unknown_dictionary(&self) -> Result<DictionaryView<'_>, DictionaryResourceError> {
        let view = self.unknown_dictionary_file.parse().map_err(|source| {
            DictionaryResourceError::Dictionary {
                path: self.unknown_dictionary_path.clone(),
                source,
            }
        })?;
        if view.kind() != Some(DictionaryKind::Unknown) {
            return Err(DictionaryResourceError::UnexpectedDictionaryKind {
                path: self.unknown_dictionary_path.clone(),
                expected: DictionaryKind::Unknown,
                actual: view.kind(),
            });
        }

        Ok(view)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::decoder::dic::DIC_VERSION;

    #[test]
    fn parses_dicrc_style_configuration() {
        let config = DictionaryConfig::parse_str(
            "dictionary-charset = utf8\n# comment\n; comment\nbos-feature = BOS/EOS,*\nunk-feature = UNKNOWN\n",
        )
        .expect("dicrc text should parse");

        assert_eq!(config.dictionary_charset(), Some("utf8"));
        assert_eq!(config.bos_feature(), Some("BOS/EOS,*"));
        assert_eq!(config.unk_feature(), Some("UNKNOWN"));
        assert_eq!(
            config
                .max_grouping_size()
                .expect("max-grouping-size should parse"),
            None
        );

        let config = DictionaryConfig::parse_str("max-grouping-size = 10\n")
            .expect("numeric dicrc value should parse");
        assert_eq!(
            config
                .max_grouping_size()
                .expect("max-grouping-size should parse"),
            Some(10)
        );
    }

    #[test]
    fn rejects_malformed_dicrc_lines() {
        let error = DictionaryConfig::parse_str("dictionary-charset utf8\n")
            .expect_err("lines without '=' must be rejected");

        assert!(matches!(
            error,
            DictionaryResourceError::InvalidConfigLine {
                line_number: 1,
                line,
            } if line == "dictionary-charset utf8"
        ));
    }

    #[test]
    fn opens_checked_in_unknown_dictionary_resources_when_available() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("mecab-dicts")
            .join("unidic-novel-v202512");
        if !path.exists() {
            return;
        }

        let resources = UnknownDictionaryResources::open(&path)
            .expect("checked-in unknown dictionary resources should open");
        let view = resources
            .unknown_dictionary()
            .expect("checked-in unk.dic should parse");

        assert_eq!(resources.dictionary_charset(), Some("utf8"));
        assert_eq!(resources.config_charset(), Some("utf8"));
        assert!(
            resources
                .bos_feature()
                .is_some_and(|feature| feature.starts_with("BOS/EOS"))
        );
        assert_eq!(resources.unk_feature(), None);
        assert_eq!(
            resources
                .max_grouping_size()
                .expect("checked-in max-grouping-size should parse"),
            Some(10)
        );
        assert_eq!(view.kind(), Some(DictionaryKind::Unknown));
        assert_eq!(view.header().version(), DIC_VERSION);
    }
}
