//! Source-bound ordinary Native load content. This is an unsealed host plan,
//! not a published load authority, MM mapping or proof of launch admission.
use crate::initial_capability_bindings::Deployment;
use crate::native_deployment_bindings::{NativeDeploymentBindings, WorkspacePolicy};
use crate::native_elf::NativeElfDeclarations;
use crate::native_load::NativeLoadRecipe;
use shared::native_notes::{AbiNote, ABI_BYTES};

#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    Reference,
    Projection,
    Deployment(crate::native_deployment_bindings::Error),
    Dependency(crate::dependency_bindings::Error),
    Elf(crate::native_elf::Error),
    Recipe(crate::native_load::Error),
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

    /// SOSNLDP1 commits geometry, exact bindings and the existing NoTls/eager
    /// loader profile. Actual bases and unsealed output bytes are not persisted.
    pub fn projection(&self) -> Vec<u8> {
        let mut out = b"SOSNLDP1".to_vec();
        out.extend_from_slice(&self.source);
        out.extend_from_slice(&self.target.workspace.to_le_bytes());
        out.extend_from_slice(&self.target.user.to_le_bytes());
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
        hash.update(b"ScriptOS Ordinary Native Load Plan v1\0");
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

    /// Materialize one host template with all member bases supplied by placement.
    /// Validate the WHOLE closure first: even distinct byte-identical members
    /// must not overlap. No output is touched on failure; this performs no MM
    /// installation, randomization, seal or process-wide publication.
    pub fn materialize(
        &self,
        member: u16,
        bases: &[u64],
        output: &mut [u8],
    ) -> Result<usize, Error> {
        let index = usize::from(member);
        let member = self.members.get(index).ok_or(Error::Reference)?;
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
        let providers: Vec<_> = member
            .providers
            .iter()
            .map(|&index| {
                (
                    &self.members[usize::from(index)].recipe,
                    bases[usize::from(index)],
                )
            })
            .collect();
        member
            .recipe
            .materialize(bases[index], &providers, output)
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
