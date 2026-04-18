//! Encoder stage helpers that turn resolved MeCab data into Vibrato dictionaries.

#[cfg(feature = "vibrato-export")]
mod vibrato_rkyv;

#[cfg(feature = "vibrato-export")]
pub use vibrato_rkyv::{
    DEFAULT_ZSTD_COMPRESSION_LEVEL, VibratoRkyvEncodeError, VibratoRkyvEncodeProgress,
    VibratoRkyvEncodeProgressUnit, VibratoRkyvEncodeStage, VibratoRkyvEncoder,
};
