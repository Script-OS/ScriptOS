//! Persistent ordinary environment choices, separate from a launch's EnvView.
//! No values, revisions, mappings, handles or current authority are stored here.
use crate::entry_contract::{EntryContract, EnvironmentMode, MAX_ENVIRONMENT_KEYS};
use crate::startup_abi::ENV_BLOCK_MAX_BYTES;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EnvironmentPolicy<'a> {
    NoEnvironment,
    /// The spawner must supply an exact service-issued EnvView at launch.
    CallerView {
        /// Canonical allowed keys, not required values or the current view's keys.
        visible_keys: &'a [&'a str],
        maximum_block_bytes: u32,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Mode,
    Capacity,
    Keys,
}

impl EnvironmentPolicy<'_> {
    /// Check only the persistent selection against a parsed entry contract.
    /// This cannot authenticate an EnvView or validate/seal an EnvBlock.
    pub fn check(&self, contract: &EntryContract<'_>) -> Result<(), Error> {
        match (self, contract.environment()) {
            (Self::NoEnvironment, EnvironmentMode::NoEnvironment) => Ok(()),
            (
                Self::CallerView {
                    visible_keys,
                    maximum_block_bytes,
                },
                EnvironmentMode::Keys,
            ) => {
                if visible_keys.len() > MAX_ENVIRONMENT_KEYS
                    || !(1..=ENV_BLOCK_MAX_BYTES).contains(maximum_block_bytes)
                {
                    return Err(Error::Capacity);
                }
                let mut previous = None;
                for &key in *visible_keys {
                    // Membership in the parsed contract also establishes the
                    // exact shared ASCII grammar and byte-length constraint.
                    if previous.is_some_and(|prior: &str| prior.as_bytes() >= key.as_bytes())
                        || !(0..contract.environment_key_count())
                            .any(|i| contract.environment_key(i) == Some(key))
                    {
                        return Err(Error::Keys);
                    }
                    previous = Some(key);
                }
                Ok(())
            }
            _ => Err(Error::Mode),
        }
    }
}
