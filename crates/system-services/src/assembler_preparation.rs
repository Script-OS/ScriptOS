//! Assembler domain-4 preparation Head recovery. Inputs must come from its authenticated raw
//! domain. This checks one immutable BootstrapPreparationRecord named by Head, not current
//! Package/Identity verification, persistence, or Ready.

use core::convert::Infallible;
use shared::bootstrap_preparation::{self as preparation, PreparationRecord};

#[derive(Debug, PartialEq, Eq)]
pub enum Error<E = Infallible> {
    Source(E),
    Input,
    ObjectLength,
    Identity,
    HeadChanged,
    Record(preparation::Error),
}

/// Head observation plus the record it names. Matching the current selector does not grant Ready.
pub struct RecoveredPreparation<'a> {
    pub object_id: [u8; 32],
    pub ref_sequence: u64,
    pub record: PreparationRecord<'a>,
}

/// `store_id` is the authenticated session store. `expected_store` is the selector binding's
/// store_id; four domains share one physical store. `head` is the independently observed
/// BootstrapPreparationHead. `Ok(None)` is verified absence. Source failures are never absence.
/// Isolated objects are not preparation facts. A structurally valid record whose catalog is not
/// the current selector is still recovered; the caller rebuilds and CAS-replaces Head.
///
/// `destination` is caller-owned. Empty Head does not require it. A present Head must copy the
/// complete object into it; this core does not allocate and does not retain a mapping.
pub fn recover<'a, E>(
    expected_store: [u8; 32],
    store_id: [u8; 32],
    anchor_generation: u64,
    head: Result<Option<([u8; 32], u64)>, E>,
    destination: &'a mut [u8],
    mut read_object: impl FnMut([u8; 32], &mut [u8]) -> Result<(u64, usize), E>,
) -> Result<Option<RecoveredPreparation<'a>>, Error<E>> {
    let head = head.map_err(Error::Source)?;
    if expected_store != store_id
        || store_id == [0; 32]
        || anchor_generation == 0
        || anchor_generation == u64::MAX
        || !valid_ref(head, anchor_generation)
    {
        return Err(Error::Input);
    }
    let Some((object_id, ref_sequence)) = head else {
        return Ok(None);
    };
    if destination.len() < preparation::HEADER_BYTES {
        return Err(Error::Input);
    }
    let (total, copied) = read_object(object_id, destination).map_err(Error::Source)?;
    if total < preparation::HEADER_BYTES as u64
        || total > preparation::MAX_BYTES as u64
        || copied as u64 != total
        || copied > destination.len()
    {
        return Err(Error::ObjectLength);
    }
    let record = PreparationRecord::parse(&destination[..copied]).map_err(Error::Record)?;
    if record.raw_object_id() != object_id || record.binding().store_id() != store_id {
        return Err(Error::Identity);
    }
    Ok(Some(RecoveredPreparation {
        object_id,
        ref_sequence,
        record,
    }))
}

pub(crate) fn valid_ref(value: Option<([u8; 32], u64)>, anchor: u64) -> bool {
    value.is_none_or(|(id, sequence)| {
        id != [0; 32] && sequence != 0 && sequence != u64::MAX && sequence <= anchor
    })
}

#[cfg(test)]
#[path = "assembler_preparation_tests.rs"]
mod tests;
