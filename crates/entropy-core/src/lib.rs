#![no_std]
#![forbid(unsafe_code)]

//! Pure RandomInterface mechanism. No authority, handle, address, IPC, clock,
//! allocator, or runtime dependency is allowed here. Source bytes are borrowed
//! for one operation and are never retained.

use hmac::{Hmac, KeyInit, Mac};
use sha2::{Digest, Sha256};
use zeroize::Zeroize;

pub const SOURCE_BATCH_BYTES: usize = 4096;
pub const SOURCE_RING_CAPACITY: usize = 8;
pub const MAX_OUTPUT_BYTES: usize = 65_536;
pub const MAX_GENERATE_CALLS: u64 = 65_536;
pub const MAX_GENERATED_BYTES: u64 = 64 * 1024 * 1024;
pub const MAX_AGE_TICKS: u64 = 6_000_000_000;
pub const SOURCE_PROFILE_VIRTIO_RNG: u32 = 1;

const INSTANTIATE: &[u8] = b"ScriptOS.EntropyInstantiate.v1\0";
const REINSTANTIATE: &[u8] = b"ScriptOS.EntropyReinstantiate.v1\0";
const SEED: &[u8] = b"ScriptOS.EntropySeed.v1\0";
const RESEED: &[u8] = b"ScriptOS.EntropyReseed.v1\0";
const FILL: &[u8] = b"ScriptOS.RandomFill.v1\0";
const BOOT_FAULT_REPLY_KEY: &[u8] = b"ScriptOS.BootFaultReplyKey.v1\0";
const TEST: &[u8] = b"ScriptOS.DeterministicTest.v1";
type HmacSha256 = Hmac<Sha256>;

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct ObjectRef {
    pub slot: u32,
    pub generation: u32,
}
impl ObjectRef {
    pub const fn new(slot: u32, generation: u32) -> Option<Self> {
        if generation == 0 {
            None
        } else {
            Some(Self { slot, generation })
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Quality {
    Cryptographic = 1,
    DeterministicTest = 2,
}
#[cfg_attr(test, derive(Debug))]
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum State {
    Unseeded = 1,
    DegradedNoEntropy = 2,
    CryptoReady = 3,
    ReseedRequired = 4,
    DeterministicTestReady = 5,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct FillContext {
    pub boot_generation: u64,
    pub root_role: u64,
    pub caller_workspace: u64,
    pub caller_workspace_generation: u32,
    pub caller_process: ObjectRef,
    pub package_instance: u64,
    pub endpoint: ObjectRef,
    pub endpoint_epoch: u64,
    pub quality: Quality,
}
impl FillContext {
    fn valid(&self) -> bool {
        self.boot_generation != 0
            && self.root_role != 0
            && self.caller_workspace != 0
            && self.caller_workspace_generation != 0
            && self.caller_process.generation != 0
            && self.package_instance != 0
            && self.endpoint.generation != 0
            && self.endpoint_epoch != 0
    }
}

#[cfg_attr(test, derive(Debug))]
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct ClockObservation {
    pub epoch: u32,
    pub ticks: u64,
}
#[cfg_attr(test, derive(Debug))]
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum SourceStatus {
    Uninitialized = 1,
    Baseline = 2,
    Consecutive = 3,
    Gap = 4,
    Quarantined = 5,
    ProviderLost = 6,
}
#[derive(Clone, Copy, PartialEq, Eq)]
#[cfg_attr(test, derive(Debug))]
pub struct SourceHealth {
    pub epoch: u64,
    pub last_sequence: u64,
    pub status: SourceStatus,
}
impl SourceHealth {
    const fn empty() -> Self {
        Self {
            epoch: 0,
            last_sequence: 0,
            status: SourceStatus::Uninitialized,
        }
    }
}
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct SourceReceipt {
    pub epoch: u64,
    pub sequence: u64,
    pub gap: bool,
}
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct GenerateReceipt {
    pub entropy_epoch: u64,
    pub output_sequence: u64,
    pub length: u32,
}
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct StateSnapshot {
    pub state: State,
    pub state_sequence: u32,
    pub entropy_epoch: u64,
    pub output_sequence: u64,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum SourceError {
    ProviderLost,
    InvalidEpochOrSequence,
    EpochRegression,
    SequenceGap,
    ScreenDistinctBytes,
    ScreenRepeatedWords,
    DigestReplay,
    Quarantined,
}
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum CoreError {
    InvalidIdentity,
    InvalidQuality,
    InvalidLength,
    InvalidClock,
    ReseedRequired,
    NotSeeded,
    Source(SourceError),
    CounterExhausted,
}

struct Drbg {
    key: [u8; 32],
    value: [u8; 32],
    reseed_counter: u64,
}
impl Drbg {
    fn hmac(key: &[u8; 32], parts: &[&[u8]]) -> [u8; 32] {
        // HMAC-SHA-256 accepts every key length, and this fixed 32-byte key
        // therefore makes the error branch structurally unreachable. Keep a
        // typed branch instead of turning a library Result into a bare panic.
        let mut mac = match HmacSha256::new_from_slice(key) {
            Ok(mac) => mac,
            Err(_) => unreachable!("fixed-size HMAC key rejected"),
        };
        for p in parts {
            mac.update(p);
        }
        mac.finalize().into_bytes().into()
    }
    fn instantiate(entropy: &[u8], nonce: &[u8], personalization: &[u8]) -> Self {
        let mut d = Self {
            key: [0; 32],
            value: [1; 32],
            reseed_counter: 1,
        };
        d.update(&[entropy, nonce, personalization]);
        d
    }
    fn update(&mut self, seed: &[&[u8]]) {
        let z = [0u8];
        let o = [1u8];
        let mut p: [&[u8]; 5] = [&self.value, &z, &[], &[], &[]];
        p[2..2 + seed.len()].clone_from_slice(seed);
        self.key = Self::hmac(&self.key, &p[..2 + seed.len()]);
        self.value = Self::hmac(&self.key, &[&self.value]);
        if !seed.is_empty() {
            let mut q: [&[u8]; 5] = [&self.value, &o, &[], &[], &[]];
            q[2..2 + seed.len()].clone_from_slice(seed);
            self.key = Self::hmac(&self.key, &q[..2 + seed.len()]);
            self.value = Self::hmac(&self.key, &[&self.value]);
        }
    }
    fn reseed(&mut self, entropy: &[u8], additional: &[u8]) {
        self.update(&[entropy, additional]);
        self.reseed_counter = 1;
    }
    fn generate(&mut self, out: &mut [u8], additional: &[u8]) {
        debug_assert!(self.reseed_counter < u64::MAX);
        if !additional.is_empty() {
            self.update(&[additional]);
        }
        let mut n = 0;
        while n < out.len() {
            self.value = Self::hmac(&self.key, &[&self.value]);
            let k = core::cmp::min(32, out.len() - n);
            out[n..n + k].copy_from_slice(&self.value[..k]);
            n += k;
        }
        if !additional.is_empty() {
            self.update(&[additional]);
        } else {
            self.update(&[]);
        }
        self.reseed_counter += 1;
    }
}
impl Drop for Drbg {
    fn drop(&mut self) {
        self.key.zeroize();
        self.value.zeroize();
        self.reseed_counter.zeroize();
    }
}

struct Ring {
    digests: [[u8; 32]; SOURCE_RING_CAPACITY],
    len: u8,
    next: u8,
}
impl Ring {
    const fn empty() -> Self {
        Self {
            digests: [[0; 32]; SOURCE_RING_CAPACITY],
            len: 0,
            next: 0,
        }
    }
    fn contains(&self, d: &[u8; 32]) -> bool {
        let mut i = 0;
        while i < self.len as usize {
            if self.digests[i] == *d {
                return true;
            }
            i += 1;
        }
        false
    }
    fn push(&mut self, d: [u8; 32]) {
        let i = self.next as usize;
        self.digests[i] = d;
        if self.len < SOURCE_RING_CAPACITY as u8 {
            self.len += 1;
        }
        self.next = ((i + 1) % SOURCE_RING_CAPACITY) as u8;
    }
    fn duplicate(&self) -> Self {
        Self {
            digests: self.digests,
            len: self.len,
            next: self.next,
        }
    }
}
impl Drop for Ring {
    fn drop(&mut self) {
        self.digests.zeroize();
    }
}
struct Health {
    facts: SourceHealth,
    ring: Ring,
}
struct Screened {
    digest: [u8; 32],
    sequence: u64,
    gap: bool,
}
impl Health {
    const fn empty() -> Self {
        Self {
            facts: SourceHealth::empty(),
            ring: Ring::empty(),
        }
    }
    fn duplicate(&self) -> Self {
        Self {
            facts: self.facts,
            ring: self.ring.duplicate(),
        }
    }
    fn screen(
        &self,
        epoch: u64,
        seq: u64,
        batch: &[u8; SOURCE_BATCH_BYTES],
    ) -> Result<(Self, Screened), SourceError> {
        if self.facts.status == SourceStatus::ProviderLost {
            return Err(SourceError::ProviderLost);
        }
        if epoch == 0 || seq == 0 {
            return Err(SourceError::InvalidEpochOrSequence);
        }
        if self.facts.status == SourceStatus::Quarantined && epoch <= self.facts.epoch {
            return Err(SourceError::Quarantined);
        }
        let digest: [u8; 32] = Sha256::digest(batch).into();
        let mut distinct = [false; 256];
        for b in batch {
            distinct[*b as usize] = true;
        }
        if distinct.iter().filter(|x| **x).count() < 32 {
            return Err(SourceError::ScreenDistinctBytes);
        }
        let mut i = 0;
        while i + 3 < SOURCE_BATCH_BYTES / 8 {
            let a = read_u64_le(batch, i * 8);
            let b = read_u64_le(batch, i * 8 + 8);
            let c = read_u64_le(batch, i * 8 + 16);
            let d = read_u64_le(batch, i * 8 + 24);
            if a == b && a == c && a == d {
                return Err(SourceError::ScreenRepeatedWords);
            }
            i += 1;
        }
        // The replay ring is scoped to the current source epoch. A provider
        // epoch transition is allowed to reuse a digest and clears the ring
        // at the candidate-state commit below.
        if self.facts.status != SourceStatus::Uninitialized
            && epoch == self.facts.epoch
            && self.ring.contains(&digest)
        {
            return Err(SourceError::DigestReplay);
        }
        let mut next = self.duplicate();
        let gap;
        if self.facts.status == SourceStatus::Uninitialized {
            next.facts = SourceHealth {
                epoch,
                last_sequence: seq,
                status: SourceStatus::Baseline,
            };
            gap = seq > 1;
        } else if epoch < self.facts.epoch {
            return Err(SourceError::EpochRegression);
        } else if epoch > self.facts.epoch {
            next.facts = SourceHealth {
                epoch,
                last_sequence: seq,
                status: SourceStatus::Baseline,
            };
            next.ring = Ring::empty();
            gap = seq > 1;
        } else {
            let expected = self
                .facts
                .last_sequence
                .checked_add(1)
                .ok_or(SourceError::InvalidEpochOrSequence)?;
            if seq == expected {
                next.facts.last_sequence = seq;
                next.facts.status = SourceStatus::Consecutive;
                gap = false;
            } else if seq > expected {
                next.facts.last_sequence = seq;
                next.facts.status = SourceStatus::Gap;
                gap = true;
            } else {
                return Err(SourceError::SequenceGap);
            }
        }
        next.ring.push(digest);
        Ok((
            next,
            Screened {
                sequence: seq,
                digest,
                gap,
            },
        ))
    }
}

fn read_u64_le(batch: &[u8; SOURCE_BATCH_BYTES], offset: usize) -> u64 {
    let mut word = [0u8; 8];
    word.copy_from_slice(&batch[offset..offset + 8]);
    u64::from_le_bytes(word)
}

pub struct ProductionEntropyCore {
    drbg: Option<Drbg>,
    health: Health,
    state: State,
    state_sequence: u32,
    entropy_epoch: u64,
    output_sequence: u64,
    generated_calls: u64,
    generated_bytes: u64,
    seeded_at: ClockObservation,
    has_clock: bool,
    boot_generation: u64,
    root_role: u64,
    source_profile: u32,
    pending: Option<PendingSeed>,
    exhausted: bool,
}

struct PendingSeed {
    epoch: u64,
    sequence: u64,
    digest: [u8; 32],
    entropy: [u8; 32],
}
impl Drop for PendingSeed {
    fn drop(&mut self) {
        self.digest.zeroize();
        self.entropy.zeroize();
    }
}
impl ProductionEntropyCore {
    pub fn production(
        boot_generation: u64,
        root_role: u64,
        source_profile: u32,
    ) -> Result<Self, CoreError> {
        if boot_generation == 0 || root_role == 0 || source_profile != SOURCE_PROFILE_VIRTIO_RNG {
            return Err(CoreError::InvalidIdentity);
        }
        Ok(Self {
            drbg: None,
            health: Health::empty(),
            state: State::Unseeded,
            state_sequence: 1,
            entropy_epoch: 0,
            output_sequence: 0,
            generated_calls: 0,
            generated_bytes: 0,
            seeded_at: ClockObservation { epoch: 0, ticks: 0 },
            has_clock: false,
            boot_generation,
            root_role,
            source_profile,
            pending: None,
            exhausted: false,
        })
    }
    pub fn snapshot(&self) -> StateSnapshot {
        StateSnapshot {
            state: self.state,
            state_sequence: self.state_sequence,
            entropy_epoch: self.entropy_epoch,
            output_sequence: self.output_sequence,
        }
    }
    pub fn source_health(&self) -> SourceHealth {
        self.health.facts
    }
    pub fn is_exhausted(&self) -> bool {
        self.exhausted
    }
    fn transition(&mut self, s: State) -> Result<(), CoreError> {
        if self.state != s {
            self.state_sequence = match self.state_sequence.checked_add(1) {
                Some(value) => value,
                None => {
                    self.exhausted = true;
                    return Err(CoreError::CounterExhausted);
                }
            };
            if self.state_sequence == 0 {
                return Err(CoreError::CounterExhausted);
            }
            self.state = s;
        }
        Ok(())
    }
    fn material(
        &self,
        batch: &[u8; SOURCE_BATCH_BYTES],
        domain: &[u8],
        epoch: u64,
        seq: u64,
    ) -> [u8; 32] {
        let mut h = Sha256::new();
        h.update(domain);
        h.update(&self.source_profile.to_le_bytes());
        h.update(&epoch.to_le_bytes());
        h.update(&seq.to_le_bytes());
        h.update(batch);
        h.finalize().into()
    }
    fn personalization(
        &self,
        domain: &[u8],
        epoch: u64,
        a: &Screened,
        b: &Screened,
        old: Option<(u64, u64)>,
        out: &mut [u8; 192],
    ) -> usize {
        let mut n = 0;
        let mut put = |x: &[u8]| {
            out[n..n + x.len()].copy_from_slice(x);
            n += x.len();
        };
        put(domain);
        put(&self.boot_generation.to_le_bytes());
        put(&self.root_role.to_le_bytes());
        put(&self.source_profile.to_le_bytes());
        put(&epoch.to_le_bytes());
        put(&a.sequence.to_le_bytes());
        put(&b.sequence.to_le_bytes());
        put(&a.digest);
        put(&b.digest);
        put(&[1]);
        if let Some((e, o)) = old {
            put(&e.to_le_bytes());
            put(&o.to_le_bytes());
        }
        n
    }
    fn source_failure(&mut self, epoch: u64, err: SourceError) -> CoreError {
        if err == SourceError::ProviderLost {
            let target = if self.entropy_epoch == 0 {
                State::DegradedNoEntropy
            } else {
                State::ReseedRequired
            };
            if let Err(fatal) = self.transition(target) {
                return fatal;
            }
            return CoreError::Source(err);
        }
        let hostile = !matches!(err, SourceError::ProviderLost);
        if hostile
            && epoch != 0
            && (self.health.facts.status == SourceStatus::Uninitialized
                || epoch > self.health.facts.epoch)
        {
            // An invalid observation establishes no baseline or ring entry,
            // but the claimed epoch itself is quarantined so it cannot be
            // retried indefinitely. Recovery must present a still newer epoch.
            self.health.facts = SourceHealth {
                epoch,
                last_sequence: 0,
                status: SourceStatus::Quarantined,
            };
            self.pending = None;
            if let Err(fatal) = self.transition(if self.entropy_epoch == 0 {
                State::DegradedNoEntropy
            } else {
                State::ReseedRequired
            }) {
                return fatal;
            }
        } else if hostile
            && self.health.facts.status != SourceStatus::Uninitialized
            && epoch <= self.health.facts.epoch
        {
            self.health.facts.status = SourceStatus::Quarantined;
            self.pending = None;
            if let Err(fatal) = self.transition(if self.entropy_epoch == 0 {
                State::DegradedNoEntropy
            } else {
                State::ReseedRequired
            }) {
                return fatal;
            }
        } else if self.drbg.is_some() {
            if let Err(fatal) = self.transition(State::ReseedRequired) {
                return fatal;
            }
        } else {
            if let Err(fatal) = self.transition(State::DegradedNoEntropy) {
                return fatal;
            }
        }
        CoreError::Source(err)
    }

    /// Screen and ingest exactly one source batch. The only retained seed fact
    /// is a derived digest/material pair; the caller owns and scrubs `batch`.
    pub fn ingest_batch(
        &mut self,
        now: ClockObservation,
        epoch: u64,
        sequence: u64,
        batch: &[u8; SOURCE_BATCH_BYTES],
    ) -> Result<SourceReceipt, CoreError> {
        if self.exhausted {
            return Err(CoreError::CounterExhausted);
        }
        if now.epoch == 0 {
            return Err(CoreError::InvalidClock);
        }
        if self.has_clock && now.epoch == self.seeded_at.epoch && now.ticks < self.seeded_at.ticks {
            if let Err(fatal) = self.transition(State::ReseedRequired) {
                return Err(fatal);
            }
            return Err(CoreError::InvalidClock);
        }
        let previous = self.health.facts;
        let (health, screened) = match self.health.screen(epoch, sequence, batch) {
            Ok(x) => x,
            Err(e) => return Err(self.source_failure(epoch, e)),
        };
        let pair_start = previous.status == SourceStatus::Uninitialized
            || epoch > previous.epoch
            || screened.gap;
        let completes = self
            .pending
            .as_ref()
            .map(|p| p.epoch == epoch && p.sequence.checked_add(1) == Some(sequence))
            .unwrap_or(false);
        if pair_start {
            let pair_state = if self.drbg.is_some() {
                State::ReseedRequired
            } else {
                State::DegradedNoEntropy
            };
            let pair_state_sequence = if self.state == pair_state {
                self.state_sequence
            } else {
                match self.state_sequence.checked_add(1) {
                    Some(value) => value,
                    None => {
                        self.exhausted = true;
                        return Err(CoreError::CounterExhausted);
                    }
                }
            };
            let entropy = self.material(batch, SEED, epoch, sequence);
            self.health = health;
            self.pending = Some(PendingSeed {
                epoch,
                sequence,
                digest: screened.digest,
                entropy,
            });
            self.state_sequence = pair_state_sequence;
            self.state = pair_state;
            return Ok(SourceReceipt {
                epoch,
                sequence,
                gap: screened.gap,
            });
        }
        if completes {
            let next_epoch = self.entropy_epoch.checked_add(1).ok_or_else(|| {
                self.exhausted = true;
                CoreError::CounterExhausted
            })?;
            let next_state_seq = if self.state == State::CryptoReady {
                self.state_sequence
            } else {
                self.state_sequence.checked_add(1).ok_or_else(|| {
                    self.exhausted = true;
                    CoreError::CounterExhausted
                })?
            };
            let pnd = match self.pending.as_ref() {
                Some(value) => value,
                None => return Err(CoreError::ReseedRequired),
            };
            let a = Screened {
                sequence: pnd.sequence,
                digest: pnd.digest,
                gap: false,
            };
            let mut nonce = self.material(batch, b"ScriptOS.EntropyNonce.v1\0", epoch, sequence);
            let old = if self.drbg.is_some() {
                Some((self.entropy_epoch, self.output_sequence))
            } else {
                None
            };
            let mut personalization = [0u8; 192];
            let plen = self.personalization(
                if old.is_some() {
                    REINSTANTIATE
                } else {
                    INSTANTIATE
                },
                epoch,
                &a,
                &screened,
                old,
                &mut personalization,
            );
            let candidate = Drbg::instantiate(&pnd.entropy, &nonce[..16], &personalization[..plen]);
            nonce.zeroize();
            personalization.zeroize();
            self.health = health;
            self.pending = None;
            self.drbg = Some(candidate);
            self.entropy_epoch = next_epoch;
            self.generated_calls = 0;
            self.generated_bytes = 0;
            self.seeded_at = now;
            self.has_clock = true;
            self.state_sequence = next_state_seq;
            self.state = State::CryptoReady;
            return Ok(SourceReceipt {
                epoch,
                sequence,
                gap: false,
            });
        }
        if self.drbg.is_some() && health.facts.status == SourceStatus::Consecutive {
            let next_epoch = self.entropy_epoch.checked_add(1).ok_or_else(|| {
                self.exhausted = true;
                CoreError::CounterExhausted
            })?;
            let next_state_seq = if self.state == State::CryptoReady {
                self.state_sequence
            } else {
                self.state_sequence.checked_add(1).ok_or_else(|| {
                    self.exhausted = true;
                    CoreError::CounterExhausted
                })?
            };
            let mut entropy = self.material(batch, SEED, epoch, sequence);
            let mut add = [0u8; 32];
            let mut h = Sha256::new();
            h.update(RESEED);
            h.update(&self.boot_generation.to_le_bytes());
            h.update(&self.root_role.to_le_bytes());
            h.update(&self.source_profile.to_le_bytes());
            h.update(&epoch.to_le_bytes());
            h.update(&sequence.to_le_bytes());
            h.update(&screened.digest);
            h.update(&next_epoch.to_le_bytes());
            h.update(&self.output_sequence.to_le_bytes());
            h.update(&[1]);
            add.copy_from_slice(&h.finalize());
            let mut candidate = match self.drbg.take() {
                Some(value) => value,
                None => {
                    entropy.zeroize();
                    add.zeroize();
                    return Err(CoreError::ReseedRequired);
                }
            };
            candidate.reseed(&entropy, &add);
            entropy.zeroize();
            add.zeroize();
            self.health = health;
            self.drbg = Some(candidate);
            self.entropy_epoch = next_epoch;
            self.generated_calls = 0;
            self.generated_bytes = 0;
            self.seeded_at = now;
            self.has_clock = true;
            self.state_sequence = next_state_seq;
            self.state = State::CryptoReady;
            return Ok(SourceReceipt {
                epoch,
                sequence,
                gap: false,
            });
        }
        self.health = health;
        Ok(SourceReceipt {
            epoch,
            sequence,
            gap: screened.gap,
        })
    }
    pub fn mark_provider_lost(&mut self) -> Result<(), CoreError> {
        self.health.facts.status = SourceStatus::ProviderLost;
        self.pending = None;
        self.drbg = None;
        self.transition(if self.entropy_epoch == 0 {
            State::DegradedNoEntropy
        } else {
            State::ReseedRequired
        })
    }
    /// Record a canonical negative source reply while the provider remains
    /// available. This is not a source-health or provider-lifecycle failure,
    /// so accepted seed material and an instantiated DRBG remain intact.
    pub fn mark_source_unavailable(&mut self) -> Result<(), CoreError> {
        if self.exhausted {
            return Err(CoreError::CounterExhausted);
        }
        if self.state == State::Unseeded {
            self.transition(State::DegradedNoEntropy)?;
        }
        Ok(())
    }
    fn fill_hash(&self, c: &FillContext, seq: u64) -> [u8; 32] {
        let mut h = Sha256::new();
        h.update(FILL);
        h.update(&c.boot_generation.to_le_bytes());
        h.update(&c.root_role.to_le_bytes());
        h.update(&c.caller_workspace.to_le_bytes());
        h.update(&c.caller_workspace_generation.to_le_bytes());
        h.update(&c.caller_process.slot.to_le_bytes());
        h.update(&c.caller_process.generation.to_le_bytes());
        h.update(&c.package_instance.to_le_bytes());
        h.update(&c.endpoint.slot.to_le_bytes());
        h.update(&c.endpoint.generation.to_le_bytes());
        h.update(&c.endpoint_epoch.to_le_bytes());
        h.update(&self.entropy_epoch.to_le_bytes());
        h.update(&seq.to_le_bytes());
        h.update(&[c.quality as u8]);
        h.finalize().into()
    }

    fn boot_fault_reply_key_hash(&self, seq: u64) -> [u8; 32] {
        let mut h = Sha256::new();
        h.update(BOOT_FAULT_REPLY_KEY);
        h.update(&self.boot_generation.to_le_bytes());
        h.update(&self.root_role.to_le_bytes());
        h.update(&self.entropy_epoch.to_le_bytes());
        h.update(&seq.to_le_bytes());
        h.finalize().into()
    }

    fn generate_with_domain<F>(
        &mut self,
        now: ClockObservation,
        out: &mut [u8],
        make_additional_input: F,
    ) -> Result<GenerateReceipt, CoreError>
    where
        F: FnOnce(&Self, u64) -> [u8; 32],
    {
        if self.drbg.is_none() || self.state != State::CryptoReady {
            return Err(
                if matches!(self.state, State::Unseeded | State::DegradedNoEntropy) {
                    CoreError::NotSeeded
                } else {
                    CoreError::ReseedRequired
                },
            );
        }
        if now.epoch == 0
            || (self.has_clock
                && (now.epoch != self.seeded_at.epoch || now.ticks < self.seeded_at.ticks))
        {
            self.transition(State::ReseedRequired)?;
            return Err(CoreError::ReseedRequired);
        }
        let age = now
            .ticks
            .checked_sub(self.seeded_at.ticks)
            .ok_or(CoreError::InvalidClock)?;
        let bytes = match self.generated_bytes.checked_add(out.len() as u64) {
            Some(value) => value,
            None => {
                self.exhausted = true;
                return Err(CoreError::CounterExhausted);
            }
        };
        let next_calls = match self.generated_calls.checked_add(1) {
            Some(value) => value,
            None => {
                self.exhausted = true;
                return Err(CoreError::CounterExhausted);
            }
        };
        if self.generated_calls >= MAX_GENERATE_CALLS
            || bytes > MAX_GENERATED_BYTES
            || age >= MAX_AGE_TICKS
        {
            self.transition(State::ReseedRequired)?;
            return Err(CoreError::ReseedRequired);
        }
        let seq = match self.output_sequence.checked_add(1) {
            Some(value) => value,
            None => {
                self.exhausted = true;
                return Err(CoreError::CounterExhausted);
            }
        };
        if seq == 0 {
            return Err(CoreError::CounterExhausted);
        }
        let mut add = make_additional_input(self, seq);
        {
            let drbg = match self.drbg.as_mut() {
                Some(drbg) if drbg.reseed_counter != u64::MAX => drbg,
                Some(_) | None => {
                    add.zeroize();
                    self.exhausted = true;
                    return Err(CoreError::CounterExhausted);
                }
            };
            drbg.generate(out, &add);
        }
        add.zeroize();
        self.output_sequence = seq;
        self.generated_calls = next_calls;
        self.generated_bytes = bytes;
        Ok(GenerateReceipt {
            entropy_epoch: self.entropy_epoch,
            output_sequence: seq,
            length: out.len() as u32,
        })
    }

    /// Dedicated bootstrap output from the same production DRBG and global output budget.
    /// A lost deposit still consumes this sequence; the caller must erase its temporary bytes.
    pub fn generate_boot_fault_reply_key(
        &mut self,
        now: ClockObservation,
        out: &mut [u8; 32],
    ) -> Result<GenerateReceipt, CoreError> {
        if self.exhausted {
            return Err(CoreError::CounterExhausted);
        }
        self.generate_with_domain(now, out, |core, seq| core.boot_fault_reply_key_hash(seq))
    }

    pub fn generate(
        &mut self,
        c: &FillContext,
        now: ClockObservation,
        out: &mut [u8],
    ) -> Result<GenerateReceipt, CoreError> {
        if !c.valid() {
            return Err(CoreError::InvalidIdentity);
        }
        if c.boot_generation != self.boot_generation || c.root_role != self.root_role {
            return Err(CoreError::InvalidIdentity);
        }
        if out.is_empty() || out.len() > MAX_OUTPUT_BYTES {
            return Err(CoreError::InvalidLength);
        }
        if self.exhausted {
            return Err(CoreError::CounterExhausted);
        }
        if c.quality != Quality::Cryptographic {
            return Err(CoreError::InvalidQuality);
        }
        self.generate_with_domain(now, out, |core, seq| core.fill_hash(c, seq))
    }
}
impl Drop for ProductionEntropyCore {
    fn drop(&mut self) {
        self.drbg = None;
        self.health = Health::empty();
    }
}

/// VERIFY-only deterministic provider mechanism. It is a distinct Rust type
/// and constructor, not a production runtime mode or flag.
pub struct DeterministicEntropyCore {
    drbg: Drbg,
    output_sequence: u64,
    exhausted: bool,
}
impl DeterministicEntropyCore {
    pub fn new() -> Self {
        let mut seed = [0u8; 48];
        for (i, byte) in seed.iter_mut().enumerate() {
            *byte = i as u8;
        }
        let drbg = Drbg::instantiate(&seed[..32], &seed[32..], TEST);
        seed.zeroize();
        Self {
            drbg,
            output_sequence: 0,
            exhausted: false,
        }
    }
    pub fn snapshot(&self) -> StateSnapshot {
        StateSnapshot {
            state: State::DeterministicTestReady,
            state_sequence: 1,
            entropy_epoch: 1,
            output_sequence: self.output_sequence,
        }
    }
    pub fn generate(
        &mut self,
        c: &FillContext,
        _now: ClockObservation,
        out: &mut [u8],
    ) -> Result<GenerateReceipt, CoreError> {
        if !c.valid() {
            return Err(CoreError::InvalidIdentity);
        }
        if c.quality != Quality::DeterministicTest {
            return Err(CoreError::InvalidQuality);
        }
        if out.is_empty() || out.len() > MAX_OUTPUT_BYTES {
            return Err(CoreError::InvalidLength);
        }
        if self.exhausted {
            return Err(CoreError::CounterExhausted);
        }
        let seq = match self.output_sequence.checked_add(1) {
            Some(value) => value,
            None => {
                self.exhausted = true;
                return Err(CoreError::CounterExhausted);
            }
        };
        if self.drbg.reseed_counter == u64::MAX {
            self.exhausted = true;
            return Err(CoreError::CounterExhausted);
        }
        let mut add = deterministic_fill_hash(c, seq);
        self.drbg.generate(out, &add);
        add.zeroize();
        self.output_sequence = seq;
        Ok(GenerateReceipt {
            entropy_epoch: 1,
            output_sequence: seq,
            length: out.len() as u32,
        })
    }
    pub fn is_exhausted(&self) -> bool {
        self.exhausted
    }
}
fn deterministic_fill_hash(c: &FillContext, seq: u64) -> [u8; 32] {
    let mut h = Sha256::new();
    h.update(FILL);
    h.update(&c.boot_generation.to_le_bytes());
    h.update(&c.root_role.to_le_bytes());
    h.update(&c.caller_workspace.to_le_bytes());
    h.update(&c.caller_workspace_generation.to_le_bytes());
    h.update(&c.caller_process.slot.to_le_bytes());
    h.update(&c.caller_process.generation.to_le_bytes());
    h.update(&c.package_instance.to_le_bytes());
    h.update(&c.endpoint.slot.to_le_bytes());
    h.update(&c.endpoint.generation.to_le_bytes());
    h.update(&c.endpoint_epoch.to_le_bytes());
    h.update(&1u64.to_le_bytes());
    h.update(&seq.to_le_bytes());
    h.update(&[Quality::DeterministicTest as u8]);
    h.finalize().into()
}
impl Drop for DeterministicEntropyCore {
    fn drop(&mut self) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mechanism_state_is_bounded() {
        assert!(core::mem::size_of::<ProductionEntropyCore>() <= 4096);
        assert!(core::mem::size_of::<DeterministicEntropyCore>() <= 4096);
    }

    fn hex<const N: usize>(s: &str) -> [u8; N] {
        let bytes = s.as_bytes();
        assert_eq!(bytes.len(), N * 2);
        let mut out = [0; N];
        for i in 0..N {
            let hi = |b: u8| match b {
                b'0'..=b'9' => b - b'0',
                b'a'..=b'f' => b - b'a' + 10,
                b'A'..=b'F' => b - b'A' + 10,
                _ => panic!(),
            };
            out[i] = hi(bytes[i * 2]) << 4 | hi(bytes[i * 2 + 1]);
        }
        out
    }
    fn batch(seed: u8) -> [u8; SOURCE_BATCH_BYTES] {
        let mut x = [0; SOURCE_BATCH_BYTES];
        for (i, b) in x.iter_mut().enumerate() {
            *b = seed.wrapping_add(i as u8).rotate_left((i % 7) as u32);
        }
        x
    }
    fn ctx(q: Quality) -> FillContext {
        FillContext {
            boot_generation: 1,
            root_role: 2,
            caller_workspace: 3,
            caller_workspace_generation: 4,
            caller_process: ObjectRef {
                slot: 0,
                generation: 5,
            },
            package_instance: 6,
            endpoint: ObjectRef {
                slot: 0,
                generation: 7,
            },
            endpoint_epoch: 8,
            quality: q,
        }
    }
    #[test]
    fn deterministic_and_slot_zero() {
        let mut a = DeterministicEntropyCore::new();
        let mut b = DeterministicEntropyCore::new();
        let mut x = [0; 64];
        let mut y = [0; 64];
        let c = ctx(Quality::DeterministicTest);
        let ra = a.generate(&c, ClockObservation { epoch: 1, ticks: 1 }, &mut x);
        let rb = b.generate(&c, ClockObservation { epoch: 1, ticks: 1 }, &mut y);
        assert!(ra.is_ok() && rb.is_ok());
        assert_eq!(x, y);
        let mut drift = ctx(Quality::DeterministicTest);
        drift.endpoint.generation = 8;
        let mut c = DeterministicEntropyCore::new();
        let mut changed = [0; 64];
        assert!(c
            .generate(
                &drift,
                ClockObservation { epoch: 1, ticks: 1 },
                &mut changed
            )
            .is_ok());
        assert_ne!(x, changed);

        let mut caller_drift = ctx(Quality::DeterministicTest);
        caller_drift.caller_workspace = 9;
        let mut d = DeterministicEntropyCore::new();
        let mut changed_again = [0; 64];
        assert!(d
            .generate(
                &caller_drift,
                ClockObservation { epoch: 1, ticks: 1 },
                &mut changed_again
            )
            .is_ok());
        assert_ne!(x, changed_again);
    }
    #[test]
    fn production_and_loss_no_reuse() {
        let mut e = ProductionEntropyCore::production(1, 2, 1).unwrap_or_else(|_| unreachable!());
        let a = batch(1);
        let b = batch(99);
        assert!(e
            .ingest_batch(ClockObservation { epoch: 1, ticks: 1 }, 1, 1, &a)
            .is_ok());
        assert!(e
            .ingest_batch(ClockObservation { epoch: 1, ticks: 2 }, 1, 2, &b)
            .is_ok());
        let c = ctx(Quality::Cryptographic);
        let mut x = [0; 32];
        let mut y = [0; 32];
        // Deliberately retain only the scalar fact: the first receipt is
        // dropped before the next call, so receipt loss cannot roll back the
        // output sequence.
        let first_sequence = match e.generate(&c, ClockObservation { epoch: 1, ticks: 2 }, &mut x) {
            Ok(receipt) => receipt.output_sequence,
            Err(_) => unreachable!(),
        };
        let r2 = e.generate(&c, ClockObservation { epoch: 1, ticks: 3 }, &mut y);
        assert!(r2.is_ok());
        assert_eq!(first_sequence, 1);
        assert!(matches!(
            r2.as_ref().map(|receipt| receipt.output_sequence),
            Ok(2)
        ));
        assert_ne!(x, y);
    }

    fn crypto_ready() -> ProductionEntropyCore {
        let mut e = ProductionEntropyCore::production(1, 2, 1).unwrap_or_else(|_| unreachable!());
        let a = batch(1);
        let b = batch(99);
        e.ingest_batch(ClockObservation { epoch: 1, ticks: 1 }, 1, 1, &a)
            .unwrap_or_else(|_| unreachable!());
        e.ingest_batch(ClockObservation { epoch: 1, ticks: 2 }, 1, 2, &b)
            .unwrap_or_else(|_| unreachable!());
        e
    }

    #[test]
    fn boot_fault_key_uses_same_guards_without_touching_output_on_failure() {
        let mut e = ProductionEntropyCore::production(1, 2, 1).unwrap_or_else(|_| unreachable!());
        let mut output = [0xa5; 32];
        assert!(
            e.generate_boot_fault_reply_key(ClockObservation { epoch: 1, ticks: 1 }, &mut output)
                == Err(CoreError::NotSeeded)
        );
        assert_eq!(output, [0xa5; 32]);

        let mut e = crypto_ready();
        let before = e.snapshot();
        assert!(
            e.generate_boot_fault_reply_key(ClockObservation { epoch: 0, ticks: 2 }, &mut output)
                == Err(CoreError::ReseedRequired)
        );
        assert_eq!(output, [0xa5; 32]);
        assert_eq!(e.snapshot().output_sequence, before.output_sequence);
        assert!(
            e.generate_boot_fault_reply_key(ClockObservation { epoch: 1, ticks: 2 }, &mut output)
                == Err(CoreError::ReseedRequired)
        );
        assert_eq!(output, [0xa5; 32]);

        let mut e = crypto_ready();
        e.mark_provider_lost().unwrap_or_else(|_| unreachable!());
        assert!(
            e.generate_boot_fault_reply_key(ClockObservation { epoch: 1, ticks: 2 }, &mut output)
                == Err(CoreError::ReseedRequired)
        );
        assert_eq!(output, [0xa5; 32]);
    }

    #[test]
    fn boot_fault_key_is_domain_separated_but_shares_counters() {
        let mut ordinary = crypto_ready();
        let mut boot = crypto_ready();
        let c = ctx(Quality::Cryptographic);
        let mut ordinary_output = [0; 32];
        let mut boot_output = [0; 32];
        let ordinary_receipt = ordinary
            .generate(
                &c,
                ClockObservation { epoch: 1, ticks: 2 },
                &mut ordinary_output,
            )
            .unwrap_or_else(|_| unreachable!());
        let boot_receipt = boot
            .generate_boot_fault_reply_key(
                ClockObservation { epoch: 1, ticks: 2 },
                &mut boot_output,
            )
            .unwrap_or_else(|_| unreachable!());
        assert_eq!(ordinary_receipt.output_sequence, 1);
        assert_eq!(boot_receipt.output_sequence, 1);
        assert_eq!(ordinary_receipt.entropy_epoch, boot_receipt.entropy_epoch);
        assert_eq!(ordinary_receipt.length, 32);
        assert_eq!(boot_receipt.length, 32);
        assert_ne!(ordinary_output, boot_output);
        assert!(ordinary.snapshot() == boot.snapshot());

        let mut lost = crypto_ready();
        let mut output = [0x3c; 32];
        let before = lost.snapshot();
        let _ = lost
            .generate_boot_fault_reply_key(ClockObservation { epoch: 1, ticks: 2 }, &mut output);
        assert_ne!(output, [0x3c; 32]);
        assert_eq!(lost.snapshot().output_sequence, before.output_sequence + 1);
        let first = output;
        let receipt = lost
            .generate(&c, ClockObservation { epoch: 1, ticks: 3 }, &mut output)
            .unwrap_or_else(|_| unreachable!());
        assert_eq!(receipt.output_sequence, 2);
        assert_ne!(first, output);
        assert_eq!(lost.generated_calls, 2);
        assert_eq!(lost.generated_bytes, 64);
    }

    #[test]
    fn boot_fault_key_respects_reseed_and_exhaustion_limits() {
        let now = ClockObservation { epoch: 1, ticks: 2 };
        for case in 0..7 {
            let mut core = crypto_ready();
            match case {
                0 => core.generated_calls = MAX_GENERATE_CALLS,
                1 => core.generated_bytes = MAX_GENERATED_BYTES - 31,
                2 => core.output_sequence = u64::MAX,
                3 => core.generated_calls = u64::MAX,
                4 => core.exhausted = true,
                5 => core.drbg.as_mut().unwrap().reseed_counter = u64::MAX,
                _ => {
                    core.mark_source_unavailable()
                        .unwrap_or_else(|_| unreachable!());
                }
            }
            if case == 6 {
                core.state = State::DegradedNoEntropy;
            }
            let before = core.output_sequence;
            let mut output = [0xA6; 32];
            assert!(core
                .generate_boot_fault_reply_key(now, &mut output)
                .is_err());
            assert_eq!(core.output_sequence, before);
            assert_eq!(output, [0xA6; 32]);
        }
        let mut core = crypto_ready();
        let mut output = [0xA6; 32];
        assert!(
            core.generate_boot_fault_reply_key(
                ClockObservation {
                    epoch: 1,
                    ticks: 2 + MAX_AGE_TICKS
                },
                &mut output,
            ) == Err(CoreError::ReseedRequired)
        );
        assert_eq!(output, [0xA6; 32]);
    }
    #[test]
    fn hostile_is_atomic() {
        let mut e = ProductionEntropyCore::production(1, 2, 1).unwrap_or_else(|_| unreachable!());
        let before = e.source_health();
        let zero = [0; SOURCE_BATCH_BYTES];
        assert!(e
            .ingest_batch(ClockObservation { epoch: 1, ticks: 1 }, 1, 1, &zero)
            .is_err());
        assert_eq!(before.status, SourceStatus::Uninitialized);
        assert_eq!(e.source_health().status, SourceStatus::Quarantined);
        assert_eq!(e.source_health().epoch, 1);
        assert_eq!(e.source_health().last_sequence, 0);
    }

    #[test]
    fn gap_and_new_epoch_require_two_batch_recovery() {
        let mut e = ProductionEntropyCore::production(1, 2, 1).unwrap_or_else(|_| unreachable!());
        let a = batch(1);
        let b = batch(2);
        let c = batch(3);
        let d = batch(4);
        let e5 = batch(5);
        let e6 = batch(6);
        assert!(e
            .ingest_batch(ClockObservation { epoch: 1, ticks: 1 }, 7, 1, &a)
            .is_ok());
        assert!(e
            .ingest_batch(ClockObservation { epoch: 1, ticks: 2 }, 7, 2, &b)
            .is_ok());
        let initial = e.snapshot();
        assert_eq!(initial.state, State::CryptoReady);
        assert_eq!(initial.entropy_epoch, 1);
        assert_eq!(initial.output_sequence, 0);
        assert!(e
            .ingest_batch(ClockObservation { epoch: 1, ticks: 3 }, 7, 4, &c)
            .is_ok());
        let gap = e.snapshot();
        assert_eq!(gap.state, State::ReseedRequired);
        assert_eq!(gap.state_sequence, initial.state_sequence + 1);
        assert_eq!(gap.entropy_epoch, initial.entropy_epoch);
        assert_eq!(gap.output_sequence, initial.output_sequence);
        assert!(e
            .ingest_batch(ClockObservation { epoch: 1, ticks: 4 }, 7, 5, &d)
            .is_ok());
        let recovered = e.snapshot();
        assert_eq!(recovered.state, State::CryptoReady);
        assert_eq!(recovered.state_sequence, gap.state_sequence + 1);
        assert_eq!(recovered.entropy_epoch, initial.entropy_epoch + 1);
        assert_eq!(recovered.output_sequence, initial.output_sequence);
        assert!(e
            .ingest_batch(ClockObservation { epoch: 1, ticks: 5 }, 8, 1, &e5)
            .is_ok());
        let new_epoch = e.snapshot();
        assert_eq!(new_epoch.state, State::ReseedRequired);
        assert_eq!(new_epoch.state_sequence, recovered.state_sequence + 1);
        assert_eq!(new_epoch.entropy_epoch, recovered.entropy_epoch);
        assert_eq!(new_epoch.output_sequence, recovered.output_sequence);
        assert!(e
            .ingest_batch(ClockObservation { epoch: 1, ticks: 6 }, 8, 2, &e6)
            .is_ok());
        let new_epoch_ready = e.snapshot();
        assert_eq!(new_epoch_ready.state, State::CryptoReady);
        assert_eq!(new_epoch_ready.state_sequence, new_epoch.state_sequence + 1);
        assert_eq!(new_epoch_ready.entropy_epoch, new_epoch.entropy_epoch + 1);
        assert_eq!(new_epoch_ready.output_sequence, new_epoch.output_sequence);
    }

    #[test]
    fn first_observed_gap_sequence_requires_its_exact_successor() {
        let mut e = ProductionEntropyCore::production(1, 2, 1).unwrap_or_else(|_| unreachable!());
        let first = batch(80);
        let successor = batch(81);
        let receipt = e
            .ingest_batch(ClockObservation { epoch: 1, ticks: 1 }, 7, 2, &first)
            .unwrap_or_else(|_| unreachable!());
        assert!(receipt.gap);
        assert_eq!(e.snapshot().state, State::DegradedNoEntropy);
        assert_eq!(e.snapshot().entropy_epoch, 0);
        assert!(e.pending.is_some());
        assert!(e
            .ingest_batch(ClockObservation { epoch: 1, ticks: 2 }, 7, 3, &successor)
            .is_ok());
        assert_eq!(e.snapshot().state, State::CryptoReady);
        assert_eq!(e.snapshot().entropy_epoch, 1);
    }

    #[test]
    fn higher_epoch_first_observed_gap_requires_its_exact_successor() {
        let mut e = ProductionEntropyCore::production(1, 2, 1).unwrap_or_else(|_| unreachable!());
        let base_a = batch(82);
        let base_b = batch(83);
        let first = batch(84);
        let successor = batch(85);
        assert!(e
            .ingest_batch(ClockObservation { epoch: 1, ticks: 1 }, 1, 1, &base_a)
            .is_ok());
        assert!(e
            .ingest_batch(ClockObservation { epoch: 1, ticks: 2 }, 1, 2, &base_b)
            .is_ok());
        let prior_entropy_epoch = e.snapshot().entropy_epoch;
        let receipt = e
            .ingest_batch(ClockObservation { epoch: 1, ticks: 3 }, 2, 4, &first)
            .unwrap_or_else(|_| unreachable!());
        assert!(receipt.gap);
        assert_eq!(e.snapshot().state, State::ReseedRequired);
        assert_eq!(e.snapshot().entropy_epoch, prior_entropy_epoch);
        assert!(e.pending.is_some());
        assert!(e
            .ingest_batch(ClockObservation { epoch: 1, ticks: 4 }, 2, 5, &successor)
            .is_ok());
        assert_eq!(e.snapshot().state, State::CryptoReady);
        assert_eq!(e.snapshot().entropy_epoch, prior_entropy_epoch + 1);
    }

    #[test]
    fn failed_first_observed_gap_health_screen_keeps_epoch_quarantined() {
        let mut e = ProductionEntropyCore::production(1, 2, 1).unwrap_or_else(|_| unreachable!());
        let bad = [0; SOURCE_BATCH_BYTES];
        let valid = batch(86);
        assert!(matches!(
            e.ingest_batch(ClockObservation { epoch: 1, ticks: 1 }, 3, 2, &bad),
            Err(CoreError::Source(SourceError::ScreenDistinctBytes))
        ));
        assert_eq!(e.source_health().status, SourceStatus::Quarantined);
        assert!(matches!(
            e.ingest_batch(ClockObservation { epoch: 1, ticks: 2 }, 3, 3, &valid),
            Err(CoreError::Source(SourceError::Quarantined))
        ));
        assert_eq!(e.source_health().status, SourceStatus::Quarantined);
        assert_eq!(e.snapshot().state, State::DegradedNoEntropy);
        assert!(e.pending.is_none());
    }

    #[test]
    fn first_observed_max_sequence_cannot_wrap_to_a_successor() {
        let mut e = ProductionEntropyCore::production(1, 2, 1).unwrap_or_else(|_| unreachable!());
        let first = batch(87);
        let receipt = e
            .ingest_batch(ClockObservation { epoch: 1, ticks: 1 }, 4, u64::MAX, &first)
            .unwrap_or_else(|_| unreachable!());
        assert!(receipt.gap);
        assert_eq!(e.source_health().last_sequence, u64::MAX);
        assert_eq!(e.snapshot().state, State::DegradedNoEntropy);
        assert!(matches!(
            e.ingest_batch(ClockObservation { epoch: 1, ticks: 2 }, 4, 1, &batch(88)),
            Err(CoreError::Source(SourceError::InvalidEpochOrSequence))
        ));
        assert_eq!(e.source_health().status, SourceStatus::Quarantined);
        assert!(e.pending.is_none());
    }

    #[test]
    fn provider_lost_rejects_zero_metadata_and_remains_terminal() {
        for (epoch, sequence, bad_seed, first_seed, next_seed) in
            [(0, 1, 89, 90, 91), (2, 0, 92, 93, 94)]
        {
            let mut e =
                ProductionEntropyCore::production(1, 2, 1).unwrap_or_else(|_| unreachable!());
            assert!(e.mark_provider_lost().is_ok());
            assert!(matches!(
                e.ingest_batch(
                    ClockObservation { epoch: 1, ticks: 1 },
                    epoch,
                    sequence,
                    &batch(bad_seed),
                ),
                Err(CoreError::Source(SourceError::ProviderLost))
            ));
            assert_eq!(e.source_health().status, SourceStatus::ProviderLost);
            assert!(matches!(
                e.ingest_batch(
                    ClockObservation { epoch: 1, ticks: 2 },
                    9,
                    1,
                    &batch(first_seed)
                ),
                Err(CoreError::Source(SourceError::ProviderLost))
            ));
            assert!(matches!(
                e.ingest_batch(
                    ClockObservation { epoch: 1, ticks: 3 },
                    9,
                    2,
                    &batch(next_seed)
                ),
                Err(CoreError::Source(SourceError::ProviderLost))
            ));
            assert_eq!(e.source_health().status, SourceStatus::ProviderLost);
            assert_eq!(e.snapshot().state, State::DegradedNoEntropy);
            assert_eq!(e.snapshot().entropy_epoch, 0);
            assert!(e.pending.is_none());
        }
    }

    #[test]
    fn ordinary_zero_metadata_is_rejected_and_claimed_epoch_quarantined() {
        for (epoch, sequence, expected_epoch, expected_last, expected_status, seed) in [
            (0, 1, 0, 0, SourceStatus::Uninitialized, 95),
            (1, 0, 1, 0, SourceStatus::Quarantined, 96),
        ] {
            let mut e =
                ProductionEntropyCore::production(1, 2, 1).unwrap_or_else(|_| unreachable!());
            assert!(matches!(
                e.ingest_batch(
                    ClockObservation { epoch: 1, ticks: 1 },
                    epoch,
                    sequence,
                    &batch(seed),
                ),
                Err(CoreError::Source(SourceError::InvalidEpochOrSequence))
            ));
            let health = e.source_health();
            assert_eq!(health.epoch, expected_epoch);
            assert_eq!(health.last_sequence, expected_last);
            assert_eq!(health.status, expected_status);
            assert_eq!(e.snapshot().state, State::DegradedNoEntropy);
            assert!(e.pending.is_none());
        }
    }

    #[test]
    fn current_epoch_screen_failure_quarantines_and_provider_loss_is_terminal() {
        let mut e = ProductionEntropyCore::production(1, 2, 1).unwrap_or_else(|_| unreachable!());
        let a = batch(8);
        let b = batch(9);
        let bad = [0; SOURCE_BATCH_BYTES];
        assert!(e
            .ingest_batch(ClockObservation { epoch: 1, ticks: 1 }, 1, 1, &a)
            .is_ok());
        assert!(e
            .ingest_batch(ClockObservation { epoch: 1, ticks: 2 }, 1, 2, &b)
            .is_ok());
        assert!(e
            .ingest_batch(ClockObservation { epoch: 1, ticks: 3 }, 1, 3, &bad)
            .is_err());
        assert_eq!(e.source_health().status, SourceStatus::Quarantined);
        assert!(e.mark_provider_lost().is_ok());
        assert_eq!(e.source_health().status, SourceStatus::ProviderLost);
        assert!(e
            .ingest_batch(ClockObservation { epoch: 1, ticks: 4 }, 1, 4, &a)
            .is_err());
    }

    #[test]
    fn source_unavailable_is_degraded_and_idempotent() {
        let mut e = ProductionEntropyCore::production(1, 2, 1).unwrap_or_else(|_| unreachable!());
        let before_health = e.source_health();
        assert!(e.mark_source_unavailable().is_ok());
        let degraded = e.snapshot();
        assert_eq!(degraded.state, State::DegradedNoEntropy);
        assert_eq!(degraded.state_sequence, 2);
        assert_eq!(e.source_health(), before_health);
        assert!(e.pending.is_none());
        assert!(e.drbg.is_none());

        assert!(e.mark_source_unavailable().is_ok());
        assert!(e.snapshot() == degraded);
        assert_eq!(e.source_health(), before_health);
    }

    #[test]
    fn source_unavailable_preserves_pending_pair() {
        let mut e = ProductionEntropyCore::production(1, 2, 1).unwrap_or_else(|_| unreachable!());
        let a = batch(58);
        let b = batch(59);
        assert!(e
            .ingest_batch(ClockObservation { epoch: 1, ticks: 1 }, 1, 1, &a)
            .is_ok());
        let health = e.source_health();
        let pending = e
            .pending
            .as_ref()
            .map(|pending| (pending.epoch, pending.sequence, pending.digest));

        assert!(e.mark_source_unavailable().is_ok());
        assert_eq!(e.source_health(), health);
        assert_eq!(
            e.pending
                .as_ref()
                .map(|pending| (pending.epoch, pending.sequence, pending.digest)),
            pending
        );
        assert!(e
            .ingest_batch(ClockObservation { epoch: 1, ticks: 2 }, 1, 2, &b)
            .is_ok());
        assert_eq!(e.snapshot().state, State::CryptoReady);
        assert_eq!(e.snapshot().entropy_epoch, 1);
    }

    #[test]
    fn source_unavailable_preserves_ready_drbg_and_counters() {
        let mut e = ProductionEntropyCore::production(1, 2, 1).unwrap_or_else(|_| unreachable!());
        let a = batch(60);
        let b = batch(61);
        assert!(e
            .ingest_batch(ClockObservation { epoch: 1, ticks: 1 }, 1, 1, &a)
            .is_ok());
        assert!(e
            .ingest_batch(ClockObservation { epoch: 1, ticks: 2 }, 1, 2, &b)
            .is_ok());
        let mut first = [0; 8];
        assert!(e
            .generate(
                &ctx(Quality::Cryptographic),
                ClockObservation { epoch: 1, ticks: 3 },
                &mut first
            )
            .is_ok());
        let before = e.snapshot();
        let health = e.source_health();
        let generated_calls = e.generated_calls;
        let generated_bytes = e.generated_bytes;

        assert!(e.mark_source_unavailable().is_ok());
        assert!(e.snapshot() == before);
        assert_eq!(e.source_health(), health);
        assert_eq!(e.generated_calls, generated_calls);
        assert_eq!(e.generated_bytes, generated_bytes);
        assert!(e.drbg.is_some());

        let mut second = [0; 8];
        let receipt = e.generate(
            &ctx(Quality::Cryptographic),
            ClockObservation { epoch: 1, ticks: 4 },
            &mut second,
        );
        assert!(receipt.is_ok());
        assert_eq!(e.snapshot().output_sequence, before.output_sequence + 1);
        assert_ne!(first, second);

        assert!(matches!(
            e.generate(
                &ctx(Quality::Cryptographic),
                ClockObservation {
                    epoch: 1,
                    ticks: 2 + MAX_AGE_TICKS
                },
                &mut second
            ),
            Err(CoreError::ReseedRequired)
        ));
        let reseed_required = e.snapshot();
        assert_eq!(reseed_required.state, State::ReseedRequired);
        assert!(e.mark_source_unavailable().is_ok());
        assert!(e.snapshot() == reseed_required);
        assert!(e.drbg.is_some());
    }

    #[test]
    fn source_unavailable_differs_from_provider_loss_and_fails_when_exhausted() {
        let mut e = ProductionEntropyCore::production(1, 2, 1).unwrap_or_else(|_| unreachable!());
        let a = batch(62);
        assert!(e
            .ingest_batch(ClockObservation { epoch: 1, ticks: 1 }, 1, 1, &a)
            .is_ok());
        assert!(e.mark_source_unavailable().is_ok());
        assert!(e.pending.is_some());
        assert_ne!(e.source_health().status, SourceStatus::ProviderLost);

        assert!(e.mark_provider_lost().is_ok());
        assert!(e.pending.is_none());
        assert_eq!(e.source_health().status, SourceStatus::ProviderLost);

        let state = e.snapshot();
        e.exhausted = true;
        assert!(matches!(
            e.mark_source_unavailable(),
            Err(CoreError::CounterExhausted)
        ));
        assert!(e.snapshot() == state);
    }

    #[test]
    fn clock_epoch_and_age_stop_before_output_effect() {
        let mut e = ProductionEntropyCore::production(1, 2, 1).unwrap_or_else(|_| unreachable!());
        let a = batch(10);
        let b = batch(11);
        assert!(e
            .ingest_batch(ClockObservation { epoch: 1, ticks: 1 }, 1, 1, &a)
            .is_ok());
        assert!(e
            .ingest_batch(ClockObservation { epoch: 1, ticks: 2 }, 1, 2, &b)
            .is_ok());
        let before = e.snapshot();
        let mut out = [0; 8];
        assert!(e
            .generate(
                &ctx(Quality::Cryptographic),
                ClockObservation { epoch: 2, ticks: 3 },
                &mut out
            )
            .is_err());
        assert_eq!(e.snapshot().output_sequence, before.output_sequence);
        let mut age_core =
            ProductionEntropyCore::production(1, 2, 1).unwrap_or_else(|_| unreachable!());
        let aa = batch(30);
        let bb = batch(31);
        assert!(age_core
            .ingest_batch(
                ClockObservation {
                    epoch: 1,
                    ticks: 100
                },
                1,
                1,
                &aa
            )
            .is_ok());
        assert!(age_core
            .ingest_batch(
                ClockObservation {
                    epoch: 1,
                    ticks: 101
                },
                1,
                2,
                &bb
            )
            .is_ok());
        let seeded_at = age_core.seeded_at;
        assert!(age_core
            .generate(
                &ctx(Quality::Cryptographic),
                ClockObservation {
                    epoch: 1,
                    ticks: 100 + MAX_AGE_TICKS - 1
                },
                &mut out
            )
            .is_ok());
        assert_eq!(age_core.seeded_at, seeded_at);
        assert!(age_core
            .generate(
                &ctx(Quality::Cryptographic),
                ClockObservation {
                    epoch: 1,
                    ticks: 101 + MAX_AGE_TICKS
                },
                &mut out
            )
            .is_err());
        assert_eq!(age_core.seeded_at, seeded_at);
        assert!(e
            .generate(
                &ctx(Quality::Cryptographic),
                ClockObservation {
                    epoch: 1,
                    ticks: 6_000_000_002
                },
                &mut out
            )
            .is_err());
        assert_eq!(e.snapshot().output_sequence, before.output_sequence);

        let mut ingest_regression =
            ProductionEntropyCore::production(1, 2, 1).unwrap_or_else(|_| unreachable!());
        let ir_a = batch(40);
        let ir_b = batch(41);
        let ir_c = batch(42);
        assert!(ingest_regression
            .ingest_batch(
                ClockObservation {
                    epoch: 7,
                    ticks: 10
                },
                1,
                1,
                &ir_a
            )
            .is_ok());
        assert!(ingest_regression
            .ingest_batch(
                ClockObservation {
                    epoch: 7,
                    ticks: 11
                },
                1,
                2,
                &ir_b
            )
            .is_ok());
        let ingest_seeded_at = ingest_regression.seeded_at;
        let ingest_before = ingest_regression.snapshot();
        assert!(matches!(
            ingest_regression.ingest_batch(
                ClockObservation {
                    epoch: 7,
                    ticks: 10
                },
                1,
                3,
                &ir_c
            ),
            Err(CoreError::InvalidClock)
        ));
        assert_eq!(ingest_regression.seeded_at, ingest_seeded_at);
        assert_eq!(
            ingest_regression.snapshot().output_sequence,
            ingest_before.output_sequence
        );

        let mut generate_regression =
            ProductionEntropyCore::production(1, 2, 1).unwrap_or_else(|_| unreachable!());
        let gr_a = batch(43);
        let gr_b = batch(44);
        assert!(generate_regression
            .ingest_batch(
                ClockObservation {
                    epoch: 8,
                    ticks: 20
                },
                1,
                1,
                &gr_a
            )
            .is_ok());
        assert!(generate_regression
            .ingest_batch(
                ClockObservation {
                    epoch: 8,
                    ticks: 21
                },
                1,
                2,
                &gr_b
            )
            .is_ok());
        let generate_seeded_at = generate_regression.seeded_at;
        let mut regression_output = [0; 8];
        assert!(matches!(
            generate_regression.generate(
                &ctx(Quality::Cryptographic),
                ClockObservation {
                    epoch: 8,
                    ticks: 20
                },
                &mut regression_output
            ),
            Err(CoreError::ReseedRequired)
        ));
        assert_eq!(generate_regression.seeded_at, generate_seeded_at);
        assert_eq!(generate_regression.snapshot().output_sequence, 0);
    }

    #[test]
    fn counter_preflight_is_terminal_and_context_is_sealed() {
        let mut e = ProductionEntropyCore::production(1, 2, 1).unwrap_or_else(|_| unreachable!());
        let a = batch(12);
        let b = batch(13);
        assert!(e
            .ingest_batch(ClockObservation { epoch: 1, ticks: 1 }, 1, 1, &a)
            .is_ok());
        assert!(e
            .ingest_batch(ClockObservation { epoch: 1, ticks: 2 }, 1, 2, &b)
            .is_ok());
        let mut wrong = ctx(Quality::Cryptographic);
        wrong.root_role = 9;
        let mut out = [0; 8];
        assert!(e
            .generate(&wrong, ClockObservation { epoch: 1, ticks: 3 }, &mut out)
            .is_err());
        e.generated_calls = MAX_GENERATE_CALLS;
        assert!(e
            .generate(
                &ctx(Quality::Cryptographic),
                ClockObservation { epoch: 1, ticks: 3 },
                &mut out
            )
            .is_err());
        assert_eq!(e.snapshot().output_sequence, 0);
    }

    #[test]
    fn replay_digest_quarantines_current_epoch() {
        let mut e = ProductionEntropyCore::production(1, 2, 1).unwrap_or_else(|_| unreachable!());
        let a = batch(14);
        let b = batch(15);
        assert!(e
            .ingest_batch(ClockObservation { epoch: 1, ticks: 1 }, 1, 1, &a)
            .is_ok());
        assert!(e
            .ingest_batch(ClockObservation { epoch: 1, ticks: 2 }, 1, 2, &b)
            .is_ok());
        assert!(e
            .ingest_batch(ClockObservation { epoch: 1, ticks: 3 }, 1, 3, &b)
            .is_err());
        assert_eq!(e.source_health().status, SourceStatus::Quarantined);
    }

    #[test]
    fn old_epoch_and_repeated_sequence_each_quarantine() {
        let mut old = ProductionEntropyCore::production(1, 2, 1).unwrap_or_else(|_| unreachable!());
        let old_a = batch(50);
        let old_b = batch(51);
        let old_c = batch(52);
        assert!(old
            .ingest_batch(ClockObservation { epoch: 1, ticks: 1 }, 2, 1, &old_a)
            .is_ok());
        assert!(old
            .ingest_batch(ClockObservation { epoch: 1, ticks: 2 }, 2, 2, &old_b)
            .is_ok());
        assert!(matches!(
            old.ingest_batch(ClockObservation { epoch: 1, ticks: 3 }, 1, 1, &old_c),
            Err(CoreError::Source(SourceError::EpochRegression))
        ));
        assert_eq!(old.source_health().status, SourceStatus::Quarantined);

        let mut repeated =
            ProductionEntropyCore::production(1, 2, 1).unwrap_or_else(|_| unreachable!());
        let repeat_a = batch(53);
        let repeat_b = batch(54);
        let repeat_c = batch(55);
        assert!(repeated
            .ingest_batch(ClockObservation { epoch: 1, ticks: 1 }, 1, 1, &repeat_a)
            .is_ok());
        assert!(repeated
            .ingest_batch(ClockObservation { epoch: 1, ticks: 2 }, 1, 2, &repeat_b)
            .is_ok());
        assert!(matches!(
            repeated.ingest_batch(ClockObservation { epoch: 1, ticks: 3 }, 1, 1, &repeat_c),
            Err(CoreError::Source(SourceError::SequenceGap))
        ));
        assert_eq!(repeated.source_health().status, SourceStatus::Quarantined);
    }

    #[test]
    fn exact_call_and_byte_budgets_have_one_last_success() {
        let mut e = ProductionEntropyCore::production(1, 2, 1).unwrap_or_else(|_| unreachable!());
        let a = batch(16);
        let b = batch(17);
        assert!(e
            .ingest_batch(ClockObservation { epoch: 1, ticks: 1 }, 1, 1, &a)
            .is_ok());
        assert!(e
            .ingest_batch(ClockObservation { epoch: 1, ticks: 2 }, 1, 2, &b)
            .is_ok());
        let c = ctx(Quality::Cryptographic);
        let mut out = [0; 1];
        let state_sequence = e.snapshot().state_sequence;
        let entropy_epoch = e.snapshot().entropy_epoch;
        let ordinary = batch(24);
        assert!(e
            .ingest_batch(ClockObservation { epoch: 1, ticks: 3 }, 1, 3, &ordinary)
            .is_ok());
        assert_eq!(e.snapshot().state_sequence, state_sequence);
        assert_eq!(e.snapshot().entropy_epoch, entropy_epoch + 1);
        e.generated_calls = MAX_GENERATE_CALLS - 1;
        assert!(e
            .generate(&c, ClockObservation { epoch: 1, ticks: 3 }, &mut out)
            .is_ok());
        assert_eq!(e.generated_calls, MAX_GENERATE_CALLS);
        assert!(e
            .generate(&c, ClockObservation { epoch: 1, ticks: 4 }, &mut out)
            .is_err());
        let mut byte_core =
            ProductionEntropyCore::production(1, 2, 1).unwrap_or_else(|_| unreachable!());
        let ba = batch(28);
        let bb = batch(29);
        assert!(byte_core
            .ingest_batch(ClockObservation { epoch: 1, ticks: 1 }, 1, 1, &ba)
            .is_ok());
        assert!(byte_core
            .ingest_batch(ClockObservation { epoch: 1, ticks: 2 }, 1, 2, &bb)
            .is_ok());
        byte_core.generated_bytes = MAX_GENERATED_BYTES - 1;
        assert!(byte_core
            .generate(&c, ClockObservation { epoch: 1, ticks: 5 }, &mut out)
            .is_ok());
        assert_eq!(byte_core.generated_bytes, MAX_GENERATED_BYTES);
        assert!(byte_core
            .generate(&c, ClockObservation { epoch: 1, ticks: 6 }, &mut out)
            .is_err());

        let mut drbg_bound =
            ProductionEntropyCore::production(1, 2, 1).unwrap_or_else(|_| unreachable!());
        let da = batch(32);
        let db = batch(33);
        assert!(drbg_bound
            .ingest_batch(ClockObservation { epoch: 1, ticks: 1 }, 1, 1, &da)
            .is_ok());
        assert!(drbg_bound
            .ingest_batch(ClockObservation { epoch: 1, ticks: 2 }, 1, 2, &db)
            .is_ok());
        drbg_bound.drbg.as_mut().unwrap().reseed_counter = u64::MAX;
        let mut bound_out = [0; 1];
        assert!(drbg_bound
            .generate(&c, ClockObservation { epoch: 1, ticks: 3 }, &mut bound_out)
            .is_err());
        assert_eq!(drbg_bound.snapshot().output_sequence, 0);

        let mut output_bound =
            ProductionEntropyCore::production(1, 2, 1).unwrap_or_else(|_| unreachable!());
        assert!(output_bound
            .ingest_batch(ClockObservation { epoch: 1, ticks: 1 }, 1, 1, &da)
            .is_ok());
        assert!(output_bound
            .ingest_batch(ClockObservation { epoch: 1, ticks: 2 }, 1, 2, &db)
            .is_ok());
        output_bound.output_sequence = u64::MAX;
        assert!(output_bound
            .generate(&c, ClockObservation { epoch: 1, ticks: 3 }, &mut bound_out)
            .is_err());
        assert!(output_bound.is_exhausted());

        let mut entropy_bound =
            ProductionEntropyCore::production(1, 2, 1).unwrap_or_else(|_| unreachable!());
        assert!(entropy_bound
            .ingest_batch(ClockObservation { epoch: 1, ticks: 1 }, 1, 1, &da)
            .is_ok());
        assert!(entropy_bound
            .ingest_batch(ClockObservation { epoch: 1, ticks: 2 }, 1, 2, &db)
            .is_ok());
        entropy_bound.entropy_epoch = u64::MAX;
        let health_before = entropy_bound.source_health();
        assert!(matches!(
            entropy_bound.ingest_batch(ClockObservation { epoch: 1, ticks: 3 }, 1, 3, &batch(56)),
            Err(CoreError::CounterExhausted)
        ));
        assert!(entropy_bound.is_exhausted());
        assert_eq!(entropy_bound.source_health(), health_before);

        let mut state_bound =
            ProductionEntropyCore::production(1, 2, 1).unwrap_or_else(|_| unreachable!());
        assert!(state_bound
            .ingest_batch(ClockObservation { epoch: 1, ticks: 1 }, 1, 1, &da)
            .is_ok());
        assert!(state_bound
            .ingest_batch(ClockObservation { epoch: 1, ticks: 2 }, 1, 2, &db)
            .is_ok());
        state_bound.state_sequence = u32::MAX;
        let state_health_before = state_bound.source_health();
        assert!(matches!(
            state_bound.ingest_batch(ClockObservation { epoch: 1, ticks: 3 }, 1, 4, &batch(57)),
            Err(CoreError::CounterExhausted)
        ));
        assert!(state_bound.is_exhausted());
        assert_eq!(state_bound.source_health(), state_health_before);
        assert!(state_bound.pending.is_none());
    }

    #[test]
    fn higher_epoch_recovery_requires_consecutive_pair_and_provider_loss_sticks() {
        let mut before =
            ProductionEntropyCore::production(1, 2, 1).unwrap_or_else(|_| unreachable!());
        let a = batch(18);
        let b = batch(19);
        let c = batch(20);
        assert!(before.mark_provider_lost().is_ok());
        assert_eq!(before.snapshot().state, State::DegradedNoEntropy);
        assert!(before
            .ingest_batch(ClockObservation { epoch: 1, ticks: 1 }, 2, 1, &a)
            .is_err());
        let mut after =
            ProductionEntropyCore::production(1, 2, 1).unwrap_or_else(|_| unreachable!());
        assert!(after
            .ingest_batch(ClockObservation { epoch: 1, ticks: 1 }, 1, 1, &a)
            .is_ok());
        assert!(after
            .ingest_batch(ClockObservation { epoch: 1, ticks: 2 }, 1, 2, &b)
            .is_ok());
        assert!(after.mark_provider_lost().is_ok());
        assert_eq!(after.snapshot().state, State::ReseedRequired);
        assert!(after
            .ingest_batch(ClockObservation { epoch: 1, ticks: 3 }, 2, 1, &c)
            .is_err());
        assert_eq!(after.source_health().status, SourceStatus::ProviderLost);
    }

    #[test]
    fn repeated_words_and_sequence_wrap_quarantine() {
        let mut e = ProductionEntropyCore::production(1, 2, 1).unwrap_or_else(|_| unreachable!());
        let good = batch(22);
        let mut repeated = batch(23);
        repeated[..32].fill(0x5a);
        assert!(e
            .ingest_batch(ClockObservation { epoch: 1, ticks: 1 }, 1, 1, &good)
            .is_ok());
        assert!(e
            .ingest_batch(ClockObservation { epoch: 1, ticks: 2 }, 1, 2, &repeated)
            .is_err());
        assert_eq!(e.source_health().status, SourceStatus::Quarantined);

        let mut wrap =
            ProductionEntropyCore::production(1, 2, 1).unwrap_or_else(|_| unreachable!());
        let wa = batch(25);
        let wb = batch(26);
        assert!(wrap
            .ingest_batch(ClockObservation { epoch: 1, ticks: 1 }, 1, 1, &wa)
            .is_ok());
        assert!(wrap
            .ingest_batch(ClockObservation { epoch: 1, ticks: 2 }, 1, 2, &wb)
            .is_ok());
        wrap.health.facts.last_sequence = u64::MAX;
        assert!(wrap
            .ingest_batch(ClockObservation { epoch: 1, ticks: 3 }, 1, 3, &batch(27))
            .is_err());
        assert_eq!(wrap.source_health().status, SourceStatus::Quarantined);
    }

    #[test]
    fn digest_ring_evicts_the_ninth_accepted_batch() {
        let mut e = ProductionEntropyCore::production(1, 2, 1).unwrap_or_else(|_| unreachable!());
        for sequence in 1..=11u64 {
            let b = batch(sequence as u8);
            assert!(e
                .ingest_batch(
                    ClockObservation {
                        epoch: 1,
                        ticks: sequence
                    },
                    1,
                    sequence,
                    &b
                )
                .is_ok());
        }
        let evicted = batch(1);
        assert!(e
            .ingest_batch(
                ClockObservation {
                    epoch: 1,
                    ticks: 12
                },
                1,
                12,
                &evicted
            )
            .is_ok());
    }

    // NIST CAVP archive:
    // https://csrc.nist.gov/CSRC/media/Projects/Cryptographic-Algorithm-Validation-Program/documents/drbg/drbgtestvectors.zip
    // drbgvectors_pr_false.zip / HMAC_DRBG.rsp, [SHA-256],
    // PredictionResistance=False, EntropyInputLen=256, NonceLen=128,
    // PersonalizationStringLen=0, AdditionalInputLen=0, ReturnedBitsLen=1024,
    // COUNT=0. The expected stream is copied from the official vector, not
    // generated by this implementation.
    #[test]
    fn nist_hmac_drbg_sha256_count_zero_with_reseed() {
        let entropy = hex::<32>("06032cd5eed33f39265f49ecb142c511da9aff2af71203bffaf34a9ca5bd9c0d");
        let nonce = hex::<16>("0e66f71edc43e42a45ad3c6fc6cdc4df");
        let reseed = hex::<32>("01920a4e669ed3a85ae8a33b35a74ad7fb2a6bb4cf395ce00334a9c9a5a5d552");
        let expected = hex::<128>("76fc79fe9b50beccc991a11b5635783a83536add03c157fb30645e611c2898bb2b1bc215000209208cd506cb28da2a51bdb03826aaf2bd2335d576d519160842e7158ad0949d1a9ec3e66ea1b1a064b005de914eac2e9d4f2d72a8616a80225422918250ff66a41bd2f864a6a38cc5b6499dc43f7f2bd09e1e0f8f5885935124");
        let mut d = Drbg::instantiate(&entropy, &nonce, &[]);
        d.reseed(&reseed, &[]);
        let mut actual = [0; 128];
        d.generate(&mut actual, &[]);
        d.generate(&mut actual, &[]);
        assert_eq!(actual, expected);
    }

    // NIST HMAC_DRBG example PDF, pp. 148-153:
    // https://csrc.nist.gov/CSRC/media/Projects/Cryptographic-Standards-and-Guidelines/documents/examples/HMAC_DRBG.pdf
    // SHA-256, prediction resistance false, empty personalization and
    // additional_input; entropy_input=00..36 and nonce=20..27.
    #[test]
    fn nist_hmac_drbg_sha256_example_pdf() {
        let entropy = hex::<55>("000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f202122232425262728292a2b2c2d2e2f30313233343536");
        let nonce = hex::<8>("2021222324252627");
        let first = hex::<64>("d67b8c1734f46fa3f763cf57c6f9f4f2dc1089bd8bc1f6f023950bfc5617635208c8501238ad7a4400defee46c640b61af77c2d1a3bfaa90ede5d207406e5403");
        let second = hex::<64>("8fdaec20f8b421407059e3588920da7eda9dce3cf8274dfa1c59c108c1d0aa9b0fa38da5c792037c4d33cd070ca7cd0c5608dba8b885654639de2187b74cb263");
        let mut d = Drbg::instantiate(&entropy, &nonce, &[]);
        let mut actual = [0; 64];
        d.generate(&mut actual, &[]);
        assert_eq!(actual, first);
        d.generate(&mut actual, &[]);
        assert_eq!(actual, second);
    }

    // Same official CAVP archive, HMAC_DRBG.rsp SHA-256 section with
    // PersonalizationStringLen=256 and AdditionalInputLen=256, COUNT=0.
    #[test]
    fn nist_hmac_drbg_sha256_additional_input() {
        let entropy = hex::<32>("40f4a4344082039f5452c3fd21aba9393d253c558728346b6954b00f0c64beb1");
        let nonce = hex::<16>("f8e297eedaf4384a12d91e5b3432c69f");
        let personalization =
            hex::<32>("11716a84a8b4e5717b61f0827cc9e56e21c0acb9b40372f68902576b50c46ba5");
        let reseed_entropy =
            hex::<32>("07402212d59681934d22d9bde4cb04d69d2fca68e184c526de933669bfa18f78");
        let reseed_additional =
            hex::<32>("604e8c8e5fd3c9368288451929c9de0e7f537493d7adba56dc400961abebe501");
        let additional_a =
            hex::<32>("34cecc853e6e379bfd1e13b8eaed00db34602e33760c590e3f75f10ea2e26951");
        let additional_b =
            hex::<32>("82b7f37cb3ca1543927659fddb13d09507fe77c941c5d60d451a9103f1b0b5e4");
        let expected = hex::<128>("3ca3ebc8cdd8280c07213c5a5f1e937ba1294c9aa682ca1a3dee63842132b8da641b340861abe7512074f6d1b9745a541ccf19cc1224967a9faa285e21d7572b3e669d9a3647c30d43c27974fbdb461d468149fc1b340d4ee6c640cfe194669d85d4a595bd1b78808e0496d0e2e38a1b9bc1d0e5273fa03cb5f041bfea7f1c9e");
        let mut d = Drbg::instantiate(&entropy, &nonce, &personalization);
        d.reseed(&reseed_entropy, &reseed_additional);
        let mut discarded = [0; 128];
        d.generate(&mut discarded, &additional_a);
        let mut actual = [0; 128];
        d.generate(&mut actual, &additional_b);
        assert_eq!(actual, expected);
    }
}
