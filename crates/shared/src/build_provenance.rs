//! Canonical detached build-provenance attestation.
//!
//! A [`PackageRevision`](crate::boot_root::RootImagePlanHeader::package_revision_digest) is the
//! immutable content/runtime-semantic/requirement identity. This record is deliberately separate:
//! it binds one exact build history to that identity without changing it. Parsing is
//! authority-free; the `boot-auth` feature adds strict Ed25519 verification against a caller-owned
//! trust roster.

pub const BUILD_PROVENANCE_MAGIC: [u8; 8] = *b"SOSPROV1";
pub const BUILD_PROVENANCE_VERSION: u16 = 1;
pub const BUILD_PROVENANCE_BYTES: usize = 512;
pub const BUILD_PROVENANCE_SIGNED_BYTES: usize = 384;
pub const BUILD_PROVENANCE_SIGNATURE_OFFSET: usize = 384;
pub const BUILD_PROVENANCE_SIGNATURE_BYTES: usize = 64;
pub const BUILD_PROVENANCE_SIGNATURE_ALGORITHM_ED25519: u16 = 1;
pub const MAX_TRUSTED_PROVENANCE_KEYS: usize = 8;
#[cfg(feature = "boot-auth")]
const BUILD_PROVENANCE_ATTESTATION_DIGEST_DOMAIN: &[u8] =
    b"ScriptOS Build Provenance Attestation Digest v1\0";
#[cfg(feature = "boot-auth")]
const PROVENANCE_SIGNING_KEY_ID_DOMAIN: &[u8] = b"ScriptOS Build Provenance KeyId v1\0";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BuildProvenanceError {
    InvalidLength,
    InvalidMagic,
    UnsupportedVersion(u16),
    UnsupportedSignatureAlgorithm(u16),
    UnknownFlags,
    NonZeroReserved,
    ZeroTrustPolicyEpoch,
    ZeroIdentity,
    InvalidTrustRoster,
    TrustPolicyEpochMismatch,
    PackageRevisionMismatch,
    UnknownSigningKey,
    InvalidVerifyingKey,
    SignatureMismatch,
}

/// Canonical facts covered by a provenance signature. Every digest identifies an immutable
/// external object or exact invocation document; raw build strings are not trusted by a loader.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BuildProvenancePayload {
    pub trust_policy_epoch: u64,
    pub package_revision_digest: [u8; 32],
    pub source_revision_digest: [u8; 32],
    pub source_content_digest: [u8; 32],
    pub compiler_identity_digest: [u8; 32],
    pub target_spec_digest: [u8; 32],
    pub cargo_invocation_digest: [u8; 32],
    pub codegen_flags_digest: [u8; 32],
    pub linker_script_digest: [u8; 32],
    pub build_environment_digest: [u8; 32],
    pub builder_identity: [u8; 32],
}

#[cfg(feature = "boot-auth")]
#[derive(Debug, PartialEq, Eq)]
pub struct VerifiedBuildProvenanceFact {
    attestation_digest: [u8; 32],
    payload: BuildProvenancePayload,
    signing_key_id: [u8; 32],
    expected_package_revision_digest: [u8; 32],
    expected_trust_policy_epoch: u64,
}

#[cfg(feature = "boot-auth")]
impl VerifiedBuildProvenanceFact {
    fn new(
        attestation_digest: [u8; 32],
        payload: BuildProvenancePayload,
        signing_key_id: [u8; 32],
        expected_package_revision_digest: [u8; 32],
        expected_trust_policy_epoch: u64,
    ) -> Result<Self, BuildProvenanceError> {
        if digest_is_zero(&attestation_digest)
            || digest_is_zero(&signing_key_id)
            || digest_is_zero(&expected_package_revision_digest)
            || expected_trust_policy_epoch == 0
        {
            return Err(BuildProvenanceError::ZeroIdentity);
        }
        if payload.package_revision_digest != expected_package_revision_digest {
            return Err(BuildProvenanceError::PackageRevisionMismatch);
        }
        if payload.trust_policy_epoch != expected_trust_policy_epoch {
            return Err(BuildProvenanceError::TrustPolicyEpochMismatch);
        }
        Ok(Self {
            attestation_digest,
            payload,
            signing_key_id,
            expected_package_revision_digest,
            expected_trust_policy_epoch,
        })
    }

    pub const fn attestation_digest(&self) -> [u8; 32] {
        self.attestation_digest
    }

    pub const fn payload(&self) -> BuildProvenancePayload {
        self.payload
    }

    pub const fn signing_key_id(&self) -> [u8; 32] {
        self.signing_key_id
    }

    pub const fn expected_package_revision_digest(&self) -> [u8; 32] {
        self.expected_package_revision_digest
    }

    pub const fn expected_trust_policy_epoch(&self) -> u64 {
        self.expected_trust_policy_epoch
    }
}

impl BuildProvenancePayload {
    pub fn validate(self) -> Result<(), BuildProvenanceError> {
        if self.trust_policy_epoch == 0 {
            return Err(BuildProvenanceError::ZeroTrustPolicyEpoch);
        }
        if [
            self.package_revision_digest,
            self.source_revision_digest,
            self.source_content_digest,
            self.compiler_identity_digest,
            self.target_spec_digest,
            self.cargo_invocation_digest,
            self.codegen_flags_digest,
            self.linker_script_digest,
            self.build_environment_digest,
            self.builder_identity,
        ]
        .iter()
        .any(digest_is_zero)
        {
            return Err(BuildProvenanceError::ZeroIdentity);
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug)]
pub struct BuildProvenanceView<'a> {
    bytes: &'a [u8],
    payload: BuildProvenancePayload,
    signing_key_id: [u8; 32],
    signature: [u8; BUILD_PROVENANCE_SIGNATURE_BYTES],
}

impl<'a> BuildProvenanceView<'a> {
    pub fn parse(bytes: &'a [u8]) -> Result<Self, BuildProvenanceError> {
        if bytes.len() != BUILD_PROVENANCE_BYTES {
            return Err(BuildProvenanceError::InvalidLength);
        }
        if bytes[..8] != BUILD_PROVENANCE_MAGIC {
            return Err(BuildProvenanceError::InvalidMagic);
        }
        let version = read_u16(bytes, 8);
        if version != BUILD_PROVENANCE_VERSION {
            return Err(BuildProvenanceError::UnsupportedVersion(version));
        }
        if read_u16(bytes, 10) as usize != BUILD_PROVENANCE_BYTES {
            return Err(BuildProvenanceError::InvalidLength);
        }
        let algorithm = read_u16(bytes, 12);
        if algorithm != BUILD_PROVENANCE_SIGNATURE_ALGORITHM_ED25519 {
            return Err(BuildProvenanceError::UnsupportedSignatureAlgorithm(
                algorithm,
            ));
        }
        if read_u16(bytes, 14) != 0 {
            return Err(BuildProvenanceError::UnknownFlags);
        }
        if !all_zero(&bytes[376..384]) || !all_zero(&bytes[448..]) {
            return Err(BuildProvenanceError::NonZeroReserved);
        }

        let payload = BuildProvenancePayload {
            trust_policy_epoch: read_u64(bytes, 16),
            package_revision_digest: read_digest(bytes, 24),
            source_revision_digest: read_digest(bytes, 56),
            source_content_digest: read_digest(bytes, 88),
            compiler_identity_digest: read_digest(bytes, 120),
            target_spec_digest: read_digest(bytes, 152),
            cargo_invocation_digest: read_digest(bytes, 184),
            codegen_flags_digest: read_digest(bytes, 216),
            linker_script_digest: read_digest(bytes, 248),
            build_environment_digest: read_digest(bytes, 280),
            builder_identity: read_digest(bytes, 312),
        };
        payload.validate()?;
        let signing_key_id = read_digest(bytes, 344);
        if digest_is_zero(&signing_key_id) {
            return Err(BuildProvenanceError::ZeroIdentity);
        }
        let mut signature = [0u8; BUILD_PROVENANCE_SIGNATURE_BYTES];
        signature.copy_from_slice(
            &bytes[BUILD_PROVENANCE_SIGNATURE_OFFSET
                ..BUILD_PROVENANCE_SIGNATURE_OFFSET + BUILD_PROVENANCE_SIGNATURE_BYTES],
        );
        if all_zero(&signature) {
            return Err(BuildProvenanceError::ZeroIdentity);
        }
        Ok(Self {
            bytes,
            payload,
            signing_key_id,
            signature,
        })
    }

    pub const fn payload(self) -> BuildProvenancePayload {
        self.payload
    }

    pub const fn signing_key_id(self) -> [u8; 32] {
        self.signing_key_id
    }

    pub const fn signature(self) -> [u8; BUILD_PROVENANCE_SIGNATURE_BYTES] {
        self.signature
    }

    pub fn signed_prefix(self) -> &'a [u8] {
        &self.bytes[..BUILD_PROVENANCE_SIGNED_BYTES]
    }
}

/// Encode the exact prefix an external provenance signer must sign. The returned bytes do not
/// form an attestation until a non-zero Ed25519 signature is attached and the full record parses.
pub fn encode_build_provenance_signed_prefix(
    payload: BuildProvenancePayload,
    signing_key_id: [u8; 32],
) -> Result<[u8; BUILD_PROVENANCE_SIGNED_BYTES], BuildProvenanceError> {
    payload.validate()?;
    if digest_is_zero(&signing_key_id) {
        return Err(BuildProvenanceError::ZeroIdentity);
    }
    let mut bytes = [0u8; BUILD_PROVENANCE_SIGNED_BYTES];
    bytes[..8].copy_from_slice(&BUILD_PROVENANCE_MAGIC);
    put_u16(&mut bytes, 8, BUILD_PROVENANCE_VERSION);
    put_u16(&mut bytes, 10, BUILD_PROVENANCE_BYTES as u16);
    put_u16(&mut bytes, 12, BUILD_PROVENANCE_SIGNATURE_ALGORITHM_ED25519);
    put_u64(&mut bytes, 16, payload.trust_policy_epoch);
    put_digest(&mut bytes, 24, payload.package_revision_digest);
    put_digest(&mut bytes, 56, payload.source_revision_digest);
    put_digest(&mut bytes, 88, payload.source_content_digest);
    put_digest(&mut bytes, 120, payload.compiler_identity_digest);
    put_digest(&mut bytes, 152, payload.target_spec_digest);
    put_digest(&mut bytes, 184, payload.cargo_invocation_digest);
    put_digest(&mut bytes, 216, payload.codegen_flags_digest);
    put_digest(&mut bytes, 248, payload.linker_script_digest);
    put_digest(&mut bytes, 280, payload.build_environment_digest);
    put_digest(&mut bytes, 312, payload.builder_identity);
    put_digest(&mut bytes, 344, signing_key_id);
    Ok(bytes)
}

pub fn encode_build_provenance_attestation(
    signed_prefix: [u8; BUILD_PROVENANCE_SIGNED_BYTES],
    signature: [u8; BUILD_PROVENANCE_SIGNATURE_BYTES],
) -> Result<[u8; BUILD_PROVENANCE_BYTES], BuildProvenanceError> {
    if all_zero(&signature) {
        return Err(BuildProvenanceError::ZeroIdentity);
    }
    let mut bytes = [0u8; BUILD_PROVENANCE_BYTES];
    bytes[..BUILD_PROVENANCE_SIGNED_BYTES].copy_from_slice(&signed_prefix);
    bytes[BUILD_PROVENANCE_SIGNATURE_OFFSET
        ..BUILD_PROVENANCE_SIGNATURE_OFFSET + BUILD_PROVENANCE_SIGNATURE_BYTES]
        .copy_from_slice(&signature);
    BuildProvenanceView::parse(&bytes)?;
    Ok(bytes)
}

#[cfg(feature = "boot-auth")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TrustedProvenanceKey {
    public_key: [u8; 32],
}

#[cfg(feature = "boot-auth")]
impl TrustedProvenanceKey {
    pub fn new(key_id: [u8; 32], public_key: [u8; 32]) -> Option<Self> {
        if digest_is_zero(&public_key) || key_id != provenance_signing_key_id(public_key) {
            None
        } else {
            Some(Self { public_key })
        }
    }

    /// Compile-time machine input needs only the public key. The key identity
    /// is always derived in the provenance domain, never separately configured.
    pub const fn from_public_key(public_key: [u8; 32]) -> Option<Self> {
        if digest_is_zero(&public_key) {
            None
        } else {
            Some(Self { public_key })
        }
    }

    pub fn key_id(self) -> [u8; 32] {
        provenance_signing_key_id(self.public_key)
    }

    pub const fn public_key(self) -> [u8; 32] {
        self.public_key
    }
}

/// Derive the only canonical policy key identity accepted by this wire version.
#[cfg(feature = "boot-auth")]
pub fn provenance_signing_key_id(public_key: [u8; 32]) -> [u8; 32] {
    let mut hasher = blake3::Hasher::new();
    hasher.update(PROVENANCE_SIGNING_KEY_ID_DOMAIN);
    hasher.update(&public_key);
    *hasher.finalize().as_bytes()
}

/// Strict signature verification is intentionally parameterized by current policy facts. The
/// attestation never carries or selects its own trusted public key.
#[cfg(feature = "boot-auth")]
pub fn verify_build_provenance_attestation(
    bytes: &[u8],
    expected_package_revision: [u8; 32],
    expected_trust_policy_epoch: u64,
    trusted_keys: &[TrustedProvenanceKey],
) -> Result<VerifiedBuildProvenanceFact, BuildProvenanceError> {
    use ed25519_dalek::{Signature, VerifyingKey};

    if expected_trust_policy_epoch == 0
        || trusted_keys.is_empty()
        || trusted_keys.len() > MAX_TRUSTED_PROVENANCE_KEYS
    {
        return Err(BuildProvenanceError::InvalidTrustRoster);
    }
    for (index, key) in trusted_keys.iter().enumerate() {
        if trusted_keys[..index]
            .iter()
            .any(|previous| previous.key_id() == key.key_id())
        {
            return Err(BuildProvenanceError::InvalidTrustRoster);
        }
        VerifyingKey::from_bytes(&key.public_key)
            .map_err(|_| BuildProvenanceError::InvalidVerifyingKey)?;
    }
    let view = BuildProvenanceView::parse(bytes)?;
    let payload = view.payload();
    if payload.trust_policy_epoch != expected_trust_policy_epoch {
        return Err(BuildProvenanceError::TrustPolicyEpochMismatch);
    }
    if payload.package_revision_digest != expected_package_revision {
        return Err(BuildProvenanceError::PackageRevisionMismatch);
    }
    let trusted = trusted_keys
        .iter()
        .find(|key| key.key_id() == view.signing_key_id())
        .ok_or(BuildProvenanceError::UnknownSigningKey)?;
    let verifying_key = VerifyingKey::from_bytes(&trusted.public_key)
        .map_err(|_| BuildProvenanceError::InvalidVerifyingKey)?;
    verifying_key
        .verify_strict(
            view.signed_prefix(),
            &Signature::from_bytes(&view.signature()),
        )
        .map_err(|_| BuildProvenanceError::SignatureMismatch)?;
    let attestation_digest = build_provenance_attestation_digest(bytes);
    VerifiedBuildProvenanceFact::new(
        attestation_digest,
        payload,
        trusted.key_id(),
        expected_package_revision,
        expected_trust_policy_epoch,
    )
}

#[cfg(feature = "boot-auth")]
fn build_provenance_attestation_digest(bytes: &[u8]) -> [u8; 32] {
    let mut hasher = blake3::Hasher::new();
    hasher.update(BUILD_PROVENANCE_ATTESTATION_DIGEST_DOMAIN);
    hasher.update(bytes);
    *hasher.finalize().as_bytes()
}

fn read_u16(bytes: &[u8], offset: usize) -> u16 {
    u16::from_le_bytes(bytes[offset..offset + 2].try_into().expect("bounded field"))
}

fn read_u64(bytes: &[u8], offset: usize) -> u64 {
    u64::from_le_bytes(bytes[offset..offset + 8].try_into().expect("bounded field"))
}

fn read_digest(bytes: &[u8], offset: usize) -> [u8; 32] {
    bytes[offset..offset + 32]
        .try_into()
        .expect("bounded digest field")
}

fn put_u16(bytes: &mut [u8], offset: usize, value: u16) {
    bytes[offset..offset + 2].copy_from_slice(&value.to_le_bytes());
}

fn put_u64(bytes: &mut [u8], offset: usize, value: u64) {
    bytes[offset..offset + 8].copy_from_slice(&value.to_le_bytes());
}

fn put_digest(bytes: &mut [u8], offset: usize, value: [u8; 32]) {
    bytes[offset..offset + 32].copy_from_slice(&value);
}

fn all_zero(bytes: &[u8]) -> bool {
    bytes.iter().all(|byte| *byte == 0)
}

const fn digest_is_zero(digest: &[u8; 32]) -> bool {
    let mut index = 0;
    while index < digest.len() {
        if digest[index] != 0 {
            return false;
        }
        index += 1;
    }
    true
}

#[cfg(all(test, feature = "boot-auth"))]
mod tests {
    use ed25519_dalek::{Signer, SigningKey};

    use super::*;

    fn payload() -> BuildProvenancePayload {
        BuildProvenancePayload {
            trust_policy_epoch: 7,
            package_revision_digest: [1; 32],
            source_revision_digest: [2; 32],
            source_content_digest: [3; 32],
            compiler_identity_digest: [4; 32],
            target_spec_digest: [5; 32],
            cargo_invocation_digest: [6; 32],
            codegen_flags_digest: [7; 32],
            linker_script_digest: [8; 32],
            build_environment_digest: [9; 32],
            builder_identity: [10; 32],
        }
    }

    fn signed() -> ([u8; BUILD_PROVENANCE_BYTES], TrustedProvenanceKey) {
        let signing = SigningKey::from_bytes(&[0x53; 32]);
        let public_key = signing.verifying_key().to_bytes();
        let key_id = provenance_signing_key_id(public_key);
        let prefix = encode_build_provenance_signed_prefix(payload(), key_id).unwrap();
        let bytes =
            encode_build_provenance_attestation(prefix, signing.sign(&prefix).to_bytes()).unwrap();
        let trusted = TrustedProvenanceKey::new(key_id, public_key).unwrap();
        (bytes, trusted)
    }

    #[test]
    fn detached_signature_binds_revision_policy_and_every_build_digest() {
        let (bytes, trusted) = signed();
        let fact = verify_build_provenance_attestation(&bytes, [1; 32], 7, &[trusted]).unwrap();
        assert_eq!(fact.payload(), payload());
        assert_eq!(fact.signing_key_id(), trusted.key_id());
        assert_eq!(fact.expected_package_revision_digest(), [1; 32]);
        assert_eq!(fact.expected_trust_policy_epoch(), 7);
        assert_eq!(
            fact.attestation_digest(),
            verify_build_provenance_attestation(&bytes, [1; 32], 7, &[trusted])
                .unwrap()
                .attestation_digest()
        );
        assert_ne!(fact.attestation_digest(), [0; 32]);
        assert_eq!(
            verify_build_provenance_attestation(&bytes, [2; 32], 7, &[trusted]),
            Err(BuildProvenanceError::PackageRevisionMismatch)
        );
        assert_eq!(
            verify_build_provenance_attestation(&bytes, [1; 32], 8, &[trusted]),
            Err(BuildProvenanceError::TrustPolicyEpochMismatch)
        );
        let mut changed = bytes;
        changed[120] ^= 1;
        assert_eq!(
            verify_build_provenance_attestation(&changed, [1; 32], 7, &[trusted]),
            Err(BuildProvenanceError::SignatureMismatch)
        );
        let mut changed_signature = bytes;
        changed_signature[BUILD_PROVENANCE_SIGNATURE_OFFSET] ^= 1;
        assert_eq!(
            verify_build_provenance_attestation(&changed_signature, [1; 32], 7, &[trusted]),
            Err(BuildProvenanceError::SignatureMismatch)
        );
        let mut reserved = bytes;
        reserved[448] = 1;
        assert_eq!(
            verify_build_provenance_attestation(&reserved, [1; 32], 7, &[trusted]),
            Err(BuildProvenanceError::NonZeroReserved)
        );
    }

    #[test]
    fn parser_rejects_reserved_signature_and_roster_ambiguity() {
        let (bytes, trusted) = signed();
        let mut reserved = bytes;
        reserved[448] = 1;
        assert_eq!(
            BuildProvenanceView::parse(&reserved).unwrap_err(),
            BuildProvenanceError::NonZeroReserved
        );
        let mut no_signature = bytes;
        no_signature[384..448].fill(0);
        assert_eq!(
            BuildProvenanceView::parse(&no_signature).unwrap_err(),
            BuildProvenanceError::ZeroIdentity
        );
        assert_eq!(
            verify_build_provenance_attestation(&bytes, [1; 32], 7, &[trusted, trusted]),
            Err(BuildProvenanceError::InvalidTrustRoster)
        );
        assert!(TrustedProvenanceKey::new([0x6b; 32], trusted.public_key()).is_none());
    }
}
