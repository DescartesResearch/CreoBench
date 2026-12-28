//! Virtual user and virtual user pool management.
//!
//! This module provides abstractions for managing virtual users and their lifecycle
//! within a load generator. Virtual users are the abstract actors that issue requests
//! during load test execution.

mod http;
mod pool;
mod user;

pub use pool::{Error, Pool};
pub use user::{Loop, VirtualUser};

use crate::transaction::LoadGeneratorId;

/// A unique identifier for a virtual user within a load generator process.
///
/// `VirtualUserId` is a thin newtype around `u32`. A virtual user is the
/// abstract actor that issues requests; each one is assigned a fresh
/// identifier when it is spawned.
///
/// Identifiers are created internally by the pool and are comparable
/// with `u32` values via the `PartialEq<u32>` implementation.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize,
)]
pub struct VirtualUserId(u32);

impl VirtualUserId {
    /// Creates a new `VirtualUserId` from a raw `u32` value.
    pub(crate) const fn new(value: u32) -> Self {
        Self(value)
    }
}

impl std::fmt::Display for VirtualUserId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}

impl PartialEq<u32> for VirtualUserId {
    fn eq(&self, other: &u32) -> bool {
        self.0 == *other
    }
}

/// Derives the seed for a virtual user's Lua `math.random` generator.
pub(crate) fn derive_script_seed(
    run_seed: u64,
    load_generator_id: LoadGeneratorId,
    virtual_user_id: VirtualUserId,
) -> u64 {
    let key = (u64::from(load_generator_id.get()) << 32) | u64::from(virtual_user_id.0);
    splitmix64(splitmix64(run_seed) ^ key)
}

/// One step of SplitMix64 (Steele, Lea & Flood): a bijective 64-bit mixer.
const fn splitmix64(x: u64) -> u64 {
    let mut z = x.wrapping_add(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::script::{RequestSpec, ScriptRunner};

    /// Builds eight request specs whose paths are drawn from `math.random`.
    const RANDOM_PATHS_SCRIPT: &str = r#"
        local function setup() return {} end
        local function requests()
            local specs = {}
            for i = 1, 8 do
                specs[i] = {
                    protocol = "http",
                    method = "GET",
                    service = "api",
                    path = "/" .. math.random(1, 1000000000),
                }
            end
            return specs
        end
        return { setup = setup, requests = requests }
    "#;

    /// The `math.random` sequence a virtual user's script sees.
    fn script_draws(run_seed: u64, load_generator: u8, virtual_user: u32) -> Vec<String> {
        let seed = derive_script_seed(
            run_seed,
            LoadGeneratorId::new(load_generator),
            VirtualUserId::new(virtual_user),
        );
        let mut runner = ScriptRunner::setup(RANDOM_PATHS_SCRIPT, seed).unwrap();
        (0..8)
            .map(|_| {
                let (_, _, RequestSpec::Http(spec)) = runner.next_user_spec().unwrap();
                spec.path
            })
            .collect()
    }

    #[test]
    fn virtual_users_with_same_run_seed_get_different_sequences() {
        assert_ne!(script_draws(42, 0, 0), script_draws(42, 0, 1));
    }

    #[test]
    fn same_seed_generator_and_user_reproduce_the_sequence() {
        assert_eq!(script_draws(42, 3, 7), script_draws(42, 3, 7));
    }

    #[test]
    fn same_virtual_user_on_different_generators_gets_different_sequences() {
        assert_ne!(script_draws(42, 0, 5), script_draws(42, 1, 5));
    }

    #[test]
    fn script_random_seeds_are_distinct_across_generators_and_users() {
        let mut seeds: Vec<u64> = (0..4)
            .flat_map(|lg| {
                (0..256).map(move |vu| {
                    derive_script_seed(7, LoadGeneratorId::new(lg), VirtualUserId::new(vu))
                })
            })
            .collect();
        let count = seeds.len();
        seeds.sort_unstable();
        seeds.dedup();
        assert_eq!(seeds.len(), count);
    }
}
