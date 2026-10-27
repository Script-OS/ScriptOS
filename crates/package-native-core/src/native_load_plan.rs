//! Source-bound ordinary Native load content. This is an unsealed host plan,
//! not a published load authority, MM mapping or proof of launch admission.
use crate::initial_capability_bindings::{Deployment, DeploymentRealm};
use crate::native_deployment_bindings::{NativeDeploymentBindings, WorkspacePolicy};
use crate::native_elf::NativeElfDeclarations;
use crate::native_load::NativeLoadRecipe;
use alloc::{vec, vec::Vec};
use shared::native_notes::{AbiNote, ABI_BYTES};

#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    Reference,
    Projection,
    Deployment(crate::native_deployment_bindings::Error),
    Dependency(crate::dependency_bindings::Error),
    Elf(crate::native_elf::Error),
    Recipe(crate::native_load::Error),
    Assembly(shared::native_assembly::Error),
}

/// The complete eager write is bases[target_member] + value, as a LE u64.
/// All three fields are derived before placement from exact checked members.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BoundRelocation {
    pub offset: u64,
    pub target_member: u16,
    pub value: u64,
}

pub struct NativeLoadMember<'a> {
    recipe: NativeLoadRecipe<'a>,
    abi: AbiNote,
    providers: Vec<u16>,
    relocations: Vec<BoundRelocation>,
}

impl<'a> NativeLoadMember<'a> {
    pub fn recipe(&self) -> &NativeLoadRecipe<'a> {
        &self.recipe
    }
    pub fn abi(&self) -> AbiNote {
        self.abi
    }
    /// Code-member ordinals in exact DT_NEEDED order, never global SONAME lookup.
    pub fn providers(&self) -> &[u16] {
        &self.providers
    }
    pub fn relocations(&self) -> &[BoundRelocation] {
        &self.relocations
    }
}

pub struct NativeLoadPlan<'a> {
    source: [u8; 32],
    target: Deployment<'a>,
    related: [u8; 32],
    namespace: Vec<u8>,
    code: Vec<u8>,
    members: Vec<NativeLoadMember<'a>>,
}

impl<'a> NativeLoadPlan<'a> {
    /// Rebuild an ordinary target from the exact local Assembly and complete checked
    /// composition. `expected_store` is independent local context. The caller must
    /// authenticate committed eligibility, current publication/trust, retention and
    /// SYSTEM grant/User admission; neither the record nor this plan supplies them.
    pub fn check_target_reference(
        deployment: &NativeDeploymentBindings<'a, '_>,
        owner: WorkspacePolicy<'_>,
        expected_store: [u8; 32],
        assembly: shared::native_assembly::NativeAssemblyRecord<'_>,
        source: &[u8],
        reference: shared::native_action::NativeTargetReference<'_>,
    ) -> Result<Self, Error> {
        if expected_store == [0; 32]
            || assembly.store_id() != expected_store
            || assembly.workspace() != owner.workspace
        {
            return Err(Error::Reference);
        }
        assembly.check_source(source).map_err(Error::Assembly)?;
        assembly
            .check_target_reference(reference)
            .map_err(Error::Assembly)?;
        Self::check_action_reference(deployment, owner, source, reference.action)
    }

    /// Resolve a pinned declaration against exact source bytes and independently
    /// checked inputs before using the original load-plan checker. Source policy,
    /// retained closure, real grants and whole-graph admission remain external.
    pub fn check_action_reference(
        deployment: &NativeDeploymentBindings<'a, '_>,
        owner: WorkspacePolicy<'_>,
        source: &[u8],
        reference: shared::native_action::NativeActionReference<'_>,
    ) -> Result<Self, Error> {
        let action = deployment
            .resolve_action_reference(owner, source, reference)
            .map_err(Error::Deployment)?;
        Self::check(deployment, owner, action.instance)
    }

    /// Derive only from this owner's actual checked Native selection. Package
    /// self/profile/provenance and all deployment policy checks have already
    /// run against the immutable graph. Current source authority is separate.
    pub fn check(
        deployment: &NativeDeploymentBindings<'a, '_>,
        owner: WorkspacePolicy<'_>,
        instance: u16,
    ) -> Result<Self, Error> {
        let capabilities = deployment.capabilities();
        let initial = capabilities
            .instances()
            .get(usize::from(instance))
            .ok_or(Error::Reference)?
            .initial();
        if initial.deployment().workspace != owner.workspace {
            return Err(Error::Reference);
        }
        let source = deployment
            .assembly_content_digest(owner)
            .map_err(Error::Deployment)?;
        let related = deployment
            .related_selection_digest(instance)
            .map_err(Error::Deployment)?;
        let code = initial.services().code();
        let graph = capabilities.graph();
        let mut members = Vec::with_capacity(code.members().len());
        for (index, member) in code.members().iter().enumerate() {
            let raw = graph
                .executable_bytes(member.node, member.executable)
                .map_err(Error::Dependency)?;
            let declarations = NativeElfDeclarations::parse(raw).map_err(Error::Elf)?;
            let recipe = NativeLoadRecipe::parse(raw).map_err(Error::Recipe)?;
            let mut providers = vec![u16::MAX; recipe.symbols().needed().len()];
            // ImportsNote covers every NEEDED ordinal, including providers
            // without a referenced dynamic symbol; do not iterate symbols here.
            for i in 0..declarations.imports().len() {
                let (ordinal, requirement) =
                    declarations.imports().get(i).ok_or(Error::Reference)?;
                let edge = code
                    .edges()
                    .iter()
                    .find(|edge| {
                        usize::from(edge.consumer) == index && edge.slot == requirement.slot
                    })
                    .ok_or(Error::Reference)?;
                let target = providers
                    .get_mut(ordinal as usize)
                    .ok_or(Error::Reference)?;
                if *target != u16::MAX {
                    return Err(Error::Reference);
                }
                *target = edge.provider;
            }
            if providers
                .iter()
                .any(|&provider| usize::from(provider) >= code.members().len())
            {
                return Err(Error::Reference);
            }
            members.push(NativeLoadMember {
                recipe,
                abi: declarations.abi(),
                providers,
                relocations: Vec::new(),
            });
        }
        // Every recipe exists before binding, so cycles and multiple direct
        // edges to one member require no recursive construction or placeholder.
        for index in 0..members.len() {
            let member = &members[index];
            let providers: Vec<_> = member
                .providers
                .iter()
                .map(|&provider| &members[usize::from(provider)].recipe)
                .collect();
            let bindings = member
                .recipe
                .relocation_bindings(&providers)
                .map_err(Error::Recipe)?;
            let relocations = bindings
                .into_iter()
                .map(|(offset, target, value)| BoundRelocation {
                    offset,
                    target_member: if target == 0 {
                        index as u16
                    } else {
                        member.providers[target - 1]
                    },
                    value,
                })
                .collect();
            members[index].relocations = relocations;
        }
        Ok(Self {
            source,
            target: initial.deployment(),
            related,
            namespace: initial.namespace_projection().to_vec(),
            code: code.code_projection(),
            members,
        })
    }

    pub fn source_assembly_content(&self) -> [u8; 32] {
        self.source
    }
    pub fn target(&self) -> Deployment<'a> {
        self.target
    }
    pub fn related_selection(&self) -> [u8; 32] {
        self.related
    }
    pub fn members(&self) -> &[NativeLoadMember<'a>] {
        &self.members
    }

    /// SOSNLDP2 commits geometry, exact bindings and the existing NoTls/eager
    /// loader profile. Actual bases and unsealed output bytes are not persisted.
    pub fn projection(&self) -> Vec<u8> {
        let mut out = b"SOSNLDP2".to_vec();
        out.extend_from_slice(&self.source);
        out.extend_from_slice(&self.target.workspace.to_le_bytes());
        let mut encoded_realm = [0; 9];
        let length = self
            .target
            .realm
            .encode_into(&mut encoded_realm)
            .expect("checked realm");
        out.extend_from_slice(&encoded_realm[..length]);
        blob(&mut out, self.target.key.as_bytes());
        out.extend_from_slice(&self.related);
        blob(&mut out, &self.namespace);
        blob(&mut out, &self.code);
        count(&mut out, self.members.len());
        for member in &self.members {
            let recipe = &member.recipe;
            let mut abi = [0; ABI_BYTES];
            member.abi.encode(&mut abi).expect("checked ABI note");
            out.extend_from_slice(&abi);
            out.extend_from_slice(&recipe.image_bytes().to_le_bytes());
            out.push(u8::from(recipe.entry().is_some()));
            if let Some(entry) = recipe.entry() {
                out.extend_from_slice(&entry.to_le_bytes());
            }
            let (start, end) = recipe.relro_pages();
            out.extend_from_slice(&start.to_le_bytes());
            out.extend_from_slice(&end.to_le_bytes());
            count(&mut out, recipe.segments().len());
            for segment in recipe.segments() {
                for value in [
                    segment.address,
                    segment.file_offset,
                    segment.file_bytes,
                    segment.memory_bytes,
                    segment.alignment,
                ] {
                    out.extend_from_slice(&value.to_le_bytes());
                }
                out.extend_from_slice(&segment.flags.to_le_bytes());
            }
            count(&mut out, member.providers.len());
            for provider in &member.providers {
                out.extend_from_slice(&provider.to_le_bytes());
            }
            count(&mut out, member.relocations.len());
            for (raw, bound) in recipe.relocations().iter().zip(&member.relocations) {
                out.extend_from_slice(&raw.offset.to_le_bytes());
                out.extend_from_slice(&raw.kind.to_le_bytes());
                out.extend_from_slice(&raw.symbol.to_le_bytes());
                out.extend_from_slice(&raw.addend.to_le_bytes());
                out.extend_from_slice(&bound.target_member.to_le_bytes());
                out.extend_from_slice(&bound.value.to_le_bytes());
            }
        }
        out
    }

    /// Binding-sensitive plan cache key, including source and loader policy.
    /// Cache contents still require trusted generation, validation and sealing.
    pub fn content_digest(&self) -> [u8; 32] {
        let bytes = self.projection();
        let mut hash = blake3::Hasher::new();
        hash.update(b"ScriptOS Ordinary Native Load Plan v2\0");
        hash.update(&(bytes.len() as u64).to_le_bytes());
        hash.update(&bytes);
        *hash.finalize().as_bytes()
    }

    /// Revalidate persisted content against this plan's independently checked
    /// source. A cache hit does not authorize a different source or target.
    pub fn check_projection(&self, bytes: &[u8]) -> Result<(), Error> {
        if self.projection() != bytes {
            return Err(Error::Projection);
        }
        Ok(())
    }

    /// Check the whole closure before any member output can be written.
    /// Even distinct byte-identical members must not overlap. The returned
    /// view borrows this exact checked plan and the complete immutable bases;
    /// materializing members cannot substitute a different plan or placement.
    /// This performs no MM installation, randomization, seal or publication.
    pub fn place<'placement>(
        &'placement self,
        bases: &'placement [u64],
    ) -> Result<NativeLoadPlacement<'placement, 'a>, Error> {
        if bases.len() != self.members.len() {
            return Err(Error::Reference);
        }
        for (index, (item, &base)) in self.members.iter().zip(bases).enumerate() {
            let end = base
                .checked_add(item.recipe.image_bytes())
                .ok_or(Error::Recipe(crate::native_load::Error::Address))?;
            if item
                .recipe
                .segments()
                .iter()
                .any(|segment| base % segment.alignment != 0)
            {
                return Err(Error::Recipe(crate::native_load::Error::Address));
            }
            for (previous, &other) in self.members[..index].iter().zip(bases) {
                // Every previous end passed checked_add in its outer iteration.
                if base < other + previous.recipe.image_bytes() && other < end {
                    return Err(Error::Recipe(crate::native_load::Error::Overlap));
                }
            }
        }
        // Every bound relocation must fit before any page of this closure can
        // be emitted. A later page cannot reveal a new placement overflow.
        for member in &self.members {
            for relocation in &member.relocations {
                bases
                    .get(usize::from(relocation.target_member))
                    .ok_or(Error::Reference)?
                    .checked_add(relocation.value)
                    .ok_or(Error::Recipe(crate::native_load::Error::Address))?;
            }
        }
        Ok(NativeLoadPlacement { plan: self, bases })
    }
}

/// One validated host placement, borrowing its source and bases for the whole
/// materialization batch. This is a data view, not a cache or runtime authority.
/// Bases cannot change while this view is still used:
///
/// ```compile_fail
/// use package_native_core::native_load_plan::NativeLoadPlan;
/// fn replace_base(plan: &NativeLoadPlan<'_>, mut bases: Vec<u64>) {
///     let placement = plan.place(&bases).unwrap();
///     bases[0] = 0;
///     placement.materialize(0, &mut []).unwrap();
/// }
/// ```
pub struct NativeLoadPlacement<'placement, 'source> {
    plan: &'placement NativeLoadPlan<'source>,
    bases: &'placement [u64],
}

impl<'placement, 'source> NativeLoadPlacement<'placement, 'source> {
    pub fn plan(&self) -> &'placement NativeLoadPlan<'source> {
        self.plan
    }

    pub fn bases(&self) -> &'placement [u64] {
        self.bases
    }

    /// Emit exactly one final LOAD page from this immutable checked placement.
    /// This performs no allocation, sealing or mapping. Gaps, unaligned offsets
    /// and a buffer other than one page are rejected without touching output.
    /// Bound relocation values were checked for the whole closure by `place`.
    pub fn materialize_page(
        &self,
        member: u16,
        offset: u64,
        output: &mut [u8],
    ) -> Result<(), Error> {
        let member = self
            .plan
            .members
            .get(usize::from(member))
            .ok_or(Error::Reference)?;
        let end = offset
            .checked_add(4096)
            .ok_or(Error::Recipe(crate::native_load::Error::Address))?;
        // Bound writes preserve the recipe's checked, sorted unique offsets.
        // Search the page range instead of scanning every relocation per page.
        let first = member.relocations.partition_point(|r| r.offset < offset);
        let last = member.relocations.partition_point(|r| r.offset < end);
        let writes = &member.relocations[first..last];
        for relocation in writes {
            if relocation
                .offset
                .checked_add(8)
                .is_none_or(|stop| stop > end)
            {
                return Err(Error::Recipe(crate::native_load::Error::Address));
            }
        }
        member
            .recipe
            .materialize_page_unrelocated(offset, output)
            .map_err(Error::Recipe)?;
        for relocation in writes {
            // The immutable placement checked target + value before any output.
            let local = (relocation.offset - offset) as usize;
            let value = self.bases[usize::from(relocation.target_member)] + relocation.value;
            output[local..local + 8].copy_from_slice(&value.to_le_bytes());
        }
        Ok(())
    }

    /// Materialize one member under the already checked closure geometry.
    /// Recipe/provider/relocation checks remain local to this output and finish
    /// before writing it. Any failure leaves this output untouched and does not
    /// invalidate the immutable placement for other members.
    pub fn materialize(&self, member: u16, output: &mut [u8]) -> Result<usize, Error> {
        let index = usize::from(member);
        let member = self.plan.members.get(index).ok_or(Error::Reference)?;
        let providers: Vec<_> = member
            .providers
            .iter()
            .map(|&index| {
                (
                    &self.plan.members[usize::from(index)].recipe,
                    self.bases[usize::from(index)],
                )
            })
            .collect();
        member
            .recipe
            .materialize(self.bases[index], &providers, output)
            .map_err(Error::Recipe)
    }
}

fn blob(out: &mut Vec<u8>, bytes: &[u8]) {
    out.extend_from_slice(&(bytes.len() as u64).to_le_bytes());
    out.extend_from_slice(bytes);
}
fn count(out: &mut Vec<u8>, count: usize) {
    out.extend_from_slice(&(count as u32).to_le_bytes());
}

/// Maximum wire size derived from the existing component bounds. This is a
/// host decoder bound, not a new runtime quota or a promise to allocate it.
pub const MAX_PROJECTION_BYTES: usize = 8
    + 32
    + 8 // Workspace.
    + 9 // Largest realm: User tag and nonzero UserId; SYSTEM is one byte.
    + 8
    + 64
    + 32
    + 8
    + crate::namespace_bindings::MAX_PROJECTION_BYTES
    + 8
    + crate::dependency_bindings::MAX_CODE_PROJECTION_BYTES
    + 4
    + crate::dependency_bindings::MAX_CODE_MEMBERS
        * (ABI_BYTES
            + 8
            + 1
            + 8
            + 16
            + 4
            + crate::native_elf::MAX_PROGRAM_HEADERS as usize * 44
            + 4
            + shared::native_notes::MAX_IMPORTS * 2
            + 4
            + crate::native_load::MAX_RELOCATIONS * 34);

/// Borrowed, UNVERIFIED SOSNLDP2 metadata. Parsing bounds the entire body but
/// neither reconstructs recipes nor establishes source/target authority.
/// Use `check` against an independently derived plan before consuming content.
pub struct NativeLoadPlanProjection<'a> {
    bytes: &'a [u8],
    source: [u8; 32],
    target: Deployment<'a>,
    related: [u8; 32],
    namespace: &'a [u8],
    code: &'a [u8],
    member_count: usize,
}

impl<'a> NativeLoadPlanProjection<'a> {
    pub fn parse(bytes: &'a [u8]) -> Result<Self, Error> {
        if bytes.len() > MAX_PROJECTION_BYTES {
            return Err(Error::Projection);
        }
        let mut r = Reader { remaining: bytes };
        if r.take(8)? != b"SOSNLDP2" {
            return Err(Error::Projection);
        }
        let source = r.array()?;
        let workspace = u64::from_le_bytes(r.array()?);
        let realm = DeploymentRealm::decode(&mut r.remaining).ok_or(Error::Projection)?;
        let key = core::str::from_utf8(r.blob(64)?).map_err(|_| Error::Projection)?;
        if workspace == 0 || !crate::external_views::valid_key(key) {
            return Err(Error::Projection);
        }
        let target = Deployment {
            workspace,
            realm,
            key,
        };
        let related = r.array()?;
        let namespace = r.blob(crate::namespace_bindings::MAX_PROJECTION_BYTES)?;
        if namespace.get(..3) != Some(&[1, 0, 1]) {
            return Err(Error::Projection);
        }
        let code = r.blob(crate::dependency_bindings::MAX_CODE_PROJECTION_BYTES)?;
        let member_count = r.count(crate::dependency_bindings::MAX_CODE_MEMBERS)?;
        if member_count == 0
            || code.len() < 76
            || usize::from(u16::from_le_bytes([code[2], code[3]])) != member_count
        {
            return Err(Error::Projection);
        }
        for _ in 0..member_count {
            let abi = AbiNote::parse(r.take(ABI_BYTES)?).map_err(|_| Error::Projection)?;
            shared::native_profile::check(&abi).map_err(|_| Error::Projection)?;
            r.take(8)?; // Image extent; geometry is checked against the real ELF.
            match r.take(1)?[0] {
                0 => {}
                1 => {
                    r.take(8)?;
                }
                _ => return Err(Error::Projection),
            }
            r.take(16)?; // RELRO start/end.
            let segments = r.count(crate::native_elf::MAX_PROGRAM_HEADERS as usize)?;
            if segments == 0 {
                return Err(Error::Projection);
            }
            r.take(segments.checked_mul(44).ok_or(Error::Projection)?)?;
            for _ in 0..r.count(shared::native_notes::MAX_IMPORTS)? {
                r.member(member_count)?;
            }
            for _ in 0..r.count(crate::native_load::MAX_RELOCATIONS)? {
                r.take(24)?; // Original offset/kind/dynsym/addend; not authority.
                r.member(member_count)?;
                r.take(8)?; // Derived target-relative value, still a claim.
            }
        }
        if !r.remaining.is_empty() {
            return Err(Error::Projection);
        }
        Ok(Self {
            bytes,
            source,
            target,
            related,
            namespace,
            code,
            member_count,
        })
    }

    pub fn source_assembly_content(&self) -> [u8; 32] {
        self.source
    }
    pub fn target(&self) -> Deployment<'a> {
        self.target
    }
    pub fn related_selection(&self) -> [u8; 32] {
        self.related
    }
    pub fn namespace(&self) -> &'a [u8] {
        self.namespace
    }
    pub fn code(&self) -> &'a [u8] {
        self.code
    }
    pub fn member_count(&self) -> usize {
        self.member_count
    }

    /// Every byte must equal the plan derived from the complete checked source.
    /// This does not authenticate that source or grant publication/launch rights.
    pub fn check(&self, expected: &NativeLoadPlan<'_>) -> Result<(), Error> {
        expected.check_projection(self.bytes)
    }
}

struct Reader<'a> {
    remaining: &'a [u8],
}
impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], Error> {
        let result = self.remaining.get(..n).ok_or(Error::Projection)?;
        self.remaining = &self.remaining[n..];
        Ok(result)
    }
    fn array<const N: usize>(&mut self) -> Result<[u8; N], Error> {
        Ok(self.take(N)?.try_into().unwrap())
    }
    fn count(&mut self, maximum: usize) -> Result<usize, Error> {
        let n = u32::from_le_bytes(self.array()?) as usize;
        if n > maximum {
            return Err(Error::Projection);
        }
        Ok(n)
    }
    fn blob(&mut self, maximum: usize) -> Result<&'a [u8], Error> {
        let n =
            usize::try_from(u64::from_le_bytes(self.array()?)).map_err(|_| Error::Projection)?;
        if n > maximum {
            return Err(Error::Projection);
        }
        self.take(n)
    }
    fn member(&mut self, count: usize) -> Result<(), Error> {
        if usize::from(u16::from_le_bytes(self.array()?)) >= count {
            return Err(Error::Projection);
        }
        Ok(())
    }
}
