use std::fmt;

use thiserror::Error;
use zerocopy::byteorder::little_endian::{I32, U32};
use zerocopy::{AsBytes, FromBytes, FromZeroes, Unaligned};

/// A single 8-byte Darts double-array unit in the checked-in MeCab build.
#[derive(AsBytes, Clone, Copy, Debug, Eq, FromBytes, FromZeroes, PartialEq, Unaligned)]
#[repr(C)]
pub struct RawDartsUnit {
    base: I32,
    check: U32,
}

impl RawDartsUnit {
    pub fn base(&self) -> i32 {
        self.base.get()
    }

    pub fn check(&self) -> u32 {
        self.check.get()
    }
}

/// Errors raised while traversing a borrowed Darts double-array.
#[derive(Debug, Error)]
pub enum DartsSearchError {
    #[error("invalid Darts unit layout")]
    InvalidUnitLayout,
    #[error("Darts base value is negative where a transition was required: {base}")]
    InvalidBaseValue { base: i32 },
    #[error("Darts index overflowed during traversal: base={base}, offset={offset}")]
    IndexOverflow { base: usize, offset: usize },
    #[error("Darts unit index {index} is out of bounds for {unit_count} units")]
    UnitIndexOutOfBounds { index: usize, unit_count: usize },
}

/// Search result returned by the checked-in Darts exact and prefix search APIs.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DartsSearchResult {
    value: u32,
    length: usize,
}

impl DartsSearchResult {
    pub fn new(value: u32, length: usize) -> Self {
        Self { value, length }
    }

    pub fn value(&self) -> u32 {
        self.value
    }

    pub fn length(&self) -> usize {
        self.length
    }
}

/// Borrowed view over the serialized Darts unit array.
#[derive(Clone, Copy)]
pub struct DartsUnitView<'a> {
    units: &'a [RawDartsUnit],
}

impl<'a> DartsUnitView<'a> {
    pub fn from_bytes(bytes: &'a [u8]) -> Result<Self, DartsSearchError> {
        let units = RawDartsUnit::slice_from(bytes).ok_or(DartsSearchError::InvalidUnitLayout)?;
        Ok(Self { units })
    }

    pub fn units(&self) -> &'a [RawDartsUnit] {
        self.units
    }

    pub fn unit_count(&self) -> usize {
        self.units.len()
    }

    pub fn exact_match_search(
        &self,
        key: &[u8],
    ) -> Result<Option<DartsSearchResult>, DartsSearchError> {
        let mut base = self.unit(0)?.base();

        for &byte in key {
            let transition = self.transition(base, byte)?;
            let Some(next_base) = transition else {
                return Ok(None);
            };
            base = next_base;
        }

        self.terminal_result(base, key.len())
    }

    pub fn common_prefix_search(
        &self,
        key: &[u8],
    ) -> Result<Vec<DartsSearchResult>, DartsSearchError> {
        let mut base = self.unit(0)?.base();
        let mut results = Vec::new();

        for (index, &byte) in key.iter().enumerate() {
            if let Some(result) = self.terminal_result(base, index)? {
                results.push(result);
            }

            let transition = self.transition(base, byte)?;
            let Some(next_base) = transition else {
                return Ok(results);
            };
            base = next_base;
        }

        if let Some(result) = self.terminal_result(base, key.len())? {
            results.push(result);
        }

        Ok(results)
    }

    fn transition(&self, base: i32, byte: u8) -> Result<Option<i32>, DartsSearchError> {
        let base_index = Self::base_index(base)?;
        let index =
            base_index
                .checked_add(byte as usize + 1)
                .ok_or(DartsSearchError::IndexOverflow {
                    base: base_index,
                    offset: byte as usize + 1,
                })?;
        let unit = self.unit(index)?;
        if unit.check() != base_index as u32 {
            return Ok(None);
        }

        Ok(Some(unit.base()))
    }

    fn terminal_result(
        &self,
        base: i32,
        length: usize,
    ) -> Result<Option<DartsSearchResult>, DartsSearchError> {
        let base_index = Self::base_index(base)?;
        let unit = self.unit(base_index)?;
        if unit.check() == base_index as u32 && unit.base() < 0 {
            let value = (-unit.base() - 1) as u32;
            return Ok(Some(DartsSearchResult::new(value, length)));
        }

        Ok(None)
    }

    fn base_index(base: i32) -> Result<usize, DartsSearchError> {
        usize::try_from(base).map_err(|_| DartsSearchError::InvalidBaseValue { base })
    }

    fn unit(&self, index: usize) -> Result<&'a RawDartsUnit, DartsSearchError> {
        self.units
            .get(index)
            .ok_or(DartsSearchError::UnitIndexOutOfBounds {
                index,
                unit_count: self.units.len(),
            })
    }
}

impl fmt::Debug for DartsUnitView<'_> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("DartsUnitView")
            .field("unit_count", &self.units.len())
            .finish()
    }
}
