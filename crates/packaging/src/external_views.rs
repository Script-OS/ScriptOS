//! Checked, authority-free descriptions of grant-backed external views.
//!
//! This component retains only the immutable input descriptors and their
//! content revisions. It does not authenticate a provider or publish a view.

use blake3::Hasher;
use shared::assembly_data_grant as dg;

pub const MAX_VIEWS: usize = 64;
pub const MAX_BINDINGS: usize = 256;
const MAX_PATH_BYTES: usize = 1024;
const MAX_COMPONENTS: usize = 32;
const MAX_COMPONENT_BYTES: usize = 64;
const DIGEST_DOMAIN: &[u8] = b"ScriptOS External Grant View v1\0";

#[derive(Clone, Copy, Debug)]
pub struct ViewInput<'a> {
    pub source_workspace: u64,
    pub source_deployment: &'a str,
    pub object: u64,
    pub owner: dg::Owner,
    pub charge: dg::Owner,
    pub bindings: &'a [ViewBinding<'a>],
}

#[derive(Clone, Copy, Debug)]
pub struct ViewBinding<'a> {
    pub path: &'a str,
    pub target: MountTarget<'a>,
}

#[derive(Clone, Copy, Debug)]
pub enum MountTarget<'a> {
    Object {
        grant: dg::DataGrantChoice<'a>,
        charge: dg::Owner,
    },
    View {
        grant: dg::DataGrantChoice<'a>,
        charge: dg::Owner,
        view: u16,
        revision: [u8; 32],
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Capacity,
    Name,
    Order,
    Overlap,
    Source,
    Grant,
    Reference,
    Cycle,
    Revision,
}

pub struct ExternalViews<'a> {
    inputs: Vec<ViewInput<'a>>,
    revisions: Vec<[u8; 32]>,
}

impl<'a> ExternalViews<'a> {
    pub fn check(inputs: &[ViewInput<'a>]) -> Result<Self, Error> {
        if inputs.len() > MAX_VIEWS {
            return Err(Error::Capacity);
        }
        let mut bindings = 0usize;
        for (index, input) in inputs.iter().enumerate() {
            if input.source_workspace == 0
                || !valid_key(input.source_deployment)
                || input.object == 0
                || !valid_owner(input.owner)
                || !valid_owner(input.charge)
            {
                return Err(Error::Source);
            }
            bindings = bindings
                .checked_add(input.bindings.len())
                .ok_or(Error::Capacity)?;
            if bindings > MAX_BINDINGS {
                return Err(Error::Capacity);
            }
            for pair in &inputs[..index] {
                if pair.source_workspace == input.source_workspace
                    && pair.source_deployment.as_bytes() == input.source_deployment.as_bytes()
                    && pair.object == input.object
                {
                    return Err(Error::Source);
                }
            }
            check_bindings(input.bindings)?;
        }

        let mut states = vec![0u8; inputs.len()];
        let mut revisions = vec![[0u8; 32]; inputs.len()];
        for i in 0..inputs.len() {
            compute_revision(i, inputs, &mut states, &mut revisions)?;
        }
        Ok(Self {
            inputs: inputs.to_vec(),
            revisions,
        })
    }

    pub fn revision(&self, view: u16) -> Result<[u8; 32], Error> {
        self.revisions
            .get(view as usize)
            .copied()
            .ok_or(Error::Reference)
    }

    pub fn target_projection(&self, target: &MountTarget<'_>) -> Result<Vec<u8>, Error> {
        if let MountTarget::View { revision, .. } = target {
            let child = check_child_source(target, &self.inputs)?;
            if *revision != self.revisions[child] {
                return Err(Error::Revision);
            }
        }
        encode_target(target)
    }

    /// Recover the local view reference from its stable source, never from a
    /// persisted input ordinal. The existing source/revision checks still apply.
    pub(crate) fn resolve_view<'b>(
        &self,
        grant: dg::DataGrantChoice<'b>,
        charge: dg::Owner,
        revision: [u8; 32],
    ) -> Result<MountTarget<'b>, Error> {
        let view = self
            .inputs
            .iter()
            .position(|input| {
                input.source_workspace == grant.source_workspace
                    && input.source_deployment == grant.source_deployment
                    && input.object == grant.object
            })
            .ok_or(Error::Source)?;
        let target = MountTarget::View {
            grant,
            charge,
            view: view as u16,
            revision,
        };
        self.target_projection(&target)?;
        Ok(target)
    }
}

fn check_bindings(bindings: &[ViewBinding<'_>]) -> Result<(), Error> {
    for (i, binding) in bindings.iter().enumerate() {
        check_path(binding.path)?;
        encode_target(&binding.target)?;
        if i != 0 {
            let previous = bindings[i - 1].path.as_bytes();
            let current = binding.path.as_bytes();
            if previous >= current {
                return Err(Error::Order);
            }
        }
        if bindings[..i]
            .iter()
            .any(|earlier| path_overlap(earlier.path.as_bytes(), binding.path.as_bytes()))
        {
            return Err(Error::Overlap);
        }
    }
    Ok(())
}

fn compute_revision(
    index: usize,
    inputs: &[ViewInput<'_>],
    states: &mut [u8],
    revisions: &mut [[u8; 32]],
) -> Result<[u8; 32], Error> {
    match states[index] {
        1 => return Err(Error::Cycle),
        2 => return Ok(revisions[index]),
        _ => {}
    }
    states[index] = 1;
    let input = inputs[index];
    let mut body = Vec::new();
    put_u64(&mut body, input.source_workspace);
    put_u16(&mut body, input.source_deployment.len());
    body.extend_from_slice(input.source_deployment.as_bytes());
    put_u64(&mut body, input.object);
    encode_owner(input.owner, &mut body);
    encode_owner(input.charge, &mut body);
    put_u16(&mut body, input.bindings.len());
    for binding in input.bindings {
        put_u16(&mut body, binding.path.len());
        body.extend_from_slice(binding.path.as_bytes());
        encode_target_with_revisions(&binding.target, inputs, states, revisions, &mut body)?;
    }
    let mut hasher = Hasher::new();
    hasher.update(DIGEST_DOMAIN);
    hasher.update(&(body.len() as u64).to_le_bytes());
    hasher.update(&body);
    let digest = *hasher.finalize().as_bytes();
    revisions[index] = digest;
    states[index] = 2;
    Ok(digest)
}

fn check_child_source(target: &MountTarget<'_>, inputs: &[ViewInput<'_>]) -> Result<usize, Error> {
    let MountTarget::View {
        grant,
        charge,
        view,
        ..
    } = target
    else {
        return Err(Error::Reference);
    };
    let child = inputs.get(*view as usize).ok_or(Error::Reference)?;
    if grant.kind != dg::ObjectKind::Directory
        || grant.source_workspace != child.source_workspace
        || grant.source_deployment != child.source_deployment
        || grant.object != child.object
        || grant.owner != child.owner
        || *charge != child.charge
    {
        return Err(Error::Source);
    }
    Ok(*view as usize)
}

fn encode_target_with_revisions(
    target: &MountTarget<'_>,
    inputs: &[ViewInput<'_>],
    states: &mut [u8],
    revisions: &mut [[u8; 32]],
    out: &mut Vec<u8>,
) -> Result<(), Error> {
    if let MountTarget::View { revision, .. } = target {
        let child = check_child_source(target, inputs)?;
        if *revision != compute_revision(child, inputs, states, revisions)? {
            return Err(Error::Revision);
        }
    }
    out.extend_from_slice(&encode_target(target)?);
    Ok(())
}

fn encode_target(target: &MountTarget<'_>) -> Result<Vec<u8>, Error> {
    let mut out = Vec::new();
    match target {
        MountTarget::Object { grant, charge } => {
            out.push(1);
            encode_grant(grant, charge, &mut out)?;
        }
        MountTarget::View {
            grant,
            charge,
            view,
            revision,
        } => {
            if grant.kind != dg::ObjectKind::Directory {
                return Err(Error::Grant);
            }
            if *view >= MAX_VIEWS as u16 {
                return Err(Error::Reference);
            }
            out.push(2);
            encode_grant(grant, charge, &mut out)?;
            out.extend_from_slice(revision);
        }
    }
    Ok(out)
}

fn encode_grant(
    grant: &dg::DataGrantChoice<'_>,
    charge: &dg::Owner,
    out: &mut Vec<u8>,
) -> Result<(), Error> {
    if grant.validate().is_err() || !valid_owner(*charge) {
        return Err(Error::Grant);
    }
    let mut bytes = [0u8; dg::BYTES];
    grant.encode(&mut bytes).map_err(|_| Error::Grant)?;
    out.extend_from_slice(&bytes);
    encode_owner(*charge, out);
    Ok(())
}

fn check_path(path: &str) -> Result<(), Error> {
    let bytes = path.as_bytes();
    if bytes.is_empty()
        || bytes.len() > MAX_PATH_BYTES
        || !bytes.starts_with(b"/")
        || bytes.ends_with(b"/")
    {
        return Err(Error::Name);
    }
    let mut count = 0;
    for part in bytes.split(|b| *b == b'/').skip(1) {
        if part.is_empty() || part.len() > MAX_COMPONENT_BYTES || part == b"." || part == b".." {
            return Err(Error::Name);
        }
        if part.iter().any(|b| *b < 32 || *b == 127 || *b == b'\\') {
            return Err(Error::Name);
        }
        count += 1;
    }
    if count == 0 || count > MAX_COMPONENTS {
        Err(Error::Name)
    } else {
        Ok(())
    }
}

fn path_overlap(a: &[u8], b: &[u8]) -> bool {
    b.starts_with(a) && b.get(a.len()) == Some(&b'/')
}

pub(crate) fn valid_key(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= dg::MAX_KEY_BYTES
        && value != "."
        && value != ".."
        && value
            .bytes()
            .all(|b| b >= 32 && b != 127 && b != b'/' && b != b'\\')
}

pub(crate) fn valid_owner(owner: dg::Owner) -> bool {
    match owner {
        dg::Owner::User { workspace, user } => workspace != 0 && user != 0,
        dg::Owner::Workspace { workspace } => workspace != 0,
    }
}

pub(crate) fn encode_owner(owner: dg::Owner, out: &mut Vec<u8>) {
    match owner {
        dg::Owner::User { workspace, user } => {
            out.push(1);
            put_u64(out, workspace);
            put_u64(out, user);
        }
        dg::Owner::Workspace { workspace } => {
            out.push(2);
            put_u64(out, workspace);
            put_u64(out, 0);
        }
    }
}

fn put_u16(out: &mut Vec<u8>, value: usize) {
    out.extend_from_slice(&(value as u16).to_le_bytes());
}
fn put_u64(out: &mut Vec<u8>, value: u64) {
    out.extend_from_slice(&value.to_le_bytes());
}
