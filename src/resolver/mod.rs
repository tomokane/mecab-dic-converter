//! Resolver stage helpers that turn decoder output into human-readable structures.

pub mod char_def;
pub mod compile_input;
pub mod debug_csv;
pub mod matrix_def;

pub use char_def::{
    CharCategoryAttributes, CharCategoryDefinition, CharDefDocument, CharDefExportError,
    CharDefResolver, CharRangeMapping, build_char_def_document, render_char_def_document,
    write_char_def_document,
};
pub use compile_input::{CompileInputExportError, CompileInputResolver};
pub use debug_csv::{
    DEFAULT_DEBUG_FEATURE_FIELD_NAMES, DebugCsvHeader, DebugCsvResolver, DebugCsvResolverError,
    DebugCsvRow, DebugDictionaryCsvTarget, TokenCandidateSource, render_debug_csv_rows,
    render_debug_csv_rows_with_header,
};
pub use matrix_def::{
    MatrixDefExportError, MatrixDefOutputMode, MatrixDefResolver,
    validate_matrix_against_dictionary, write_matrix_def_from_views,
};
