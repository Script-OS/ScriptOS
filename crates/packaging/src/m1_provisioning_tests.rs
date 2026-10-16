// Synthetic complete-source controls use independently checked Manifest provisioning.
// Reapproval updates the actual plan/image digests; detached attestations remain valid.
use shared::{bootstrap_catalog::CatalogBinding, build_provenance::TrustedProvenanceKey};

fn provisioning_manifest(
    topology: M1BootTopologyPolicyProfile<'static>,
    catalog: CatalogBinding,
    epoch: u64,
    keys: &'static [TrustedProvenanceKey],
) -> MachineGenerationManifest<'static, 'static> {
    let base = machine_for(topology);
    let manifest = MachineGenerationManifest::new_m1(
        base.machine_policy_epoch(),
        base.boot_resource(),
        base.block_resource_digest(),
        base.logical_block_bytes(),
        base.control_pages(),
        base.slots(),
        base.m1_kernel_bootstrap_profiles().unwrap(),
        base.kernel_device_aperture(),
        base.candidate_attempt_ceiling(),
        base.trusted_keys(),
        epoch,
        keys,
        topology,
        catalog,
    )
    .unwrap();
    manifest.validate().unwrap();
    manifest
}

fn provisioning_objects(input: &NormalFixture) -> Vec<BootBundleObject> {
    let view = BootBundleView::parse(&input.bytes).unwrap();
    (0..view.header().object_count as usize)
        .map(|index| BootBundleObject {
            kind: view.object(index).unwrap().kind,
            bytes: view.object_bytes(index).unwrap().to_vec(),
        })
        .collect()
}

fn reapproved_startup(system: bool, replacements: &[(usize, Vec<u8>)]) -> NormalFixture {
    let input = fixture(system, &[]);
    let mut objects = provisioning_objects(&input);
    let mut roots = input.approved.roots().roots().to_vec();
    for (index, startup) in replacements {
        let row = test_root_objects_with_startup(
            *index,
            roots[*index].system_workspace_id,
            roots.len(),
            false,
            startup.clone(),
        );
        for (offset, bytes) in row.into_iter().enumerate() {
            objects[index * 4 + offset].bytes = bytes;
        }
        let digest = |offset: usize| {
            let object = &objects[index * 4 + offset];
            boot_object_digest(object.kind, &object.bytes)
        };
        roots[*index].root_image_plan_digest = digest(0);
        roots[*index].execution_context_digest = digest(1);
        roots[*index].initial_handle_plan_digest = digest(2);
        roots[*index].root_image_bytes_digest = digest(3);
    }
    let roots = Box::leak(roots.into_boxed_slice());
    let set = BootServiceSetPolicyProfile::new_with_runtime_memory(
        roots,
        input.approved.roots().runtime_memory().unwrap(),
    )
    .unwrap();
    let approved = M1WorkspaceBootPolicyProfile::new(
        system,
        set,
        input.approved.kernel_revision_digest(),
        input.approved.kernel_plan_digest(),
        input.approved.kernel_image_digest(),
    )
    .unwrap();
    let bytes = local_bundle_from_objects(roots, 7, objects);
    // The old local source gate must accept these exact reapproved objects independently.
    validate_approved_local_bundle(&bytes, approved, &input.kernel, 7).unwrap();
    NormalFixture {
        approved,
        kernel: input.kernel,
        bytes,
    }
}

fn provisioning_source(
    system: &NormalFixture,
    normal: &NormalFixture,
    manifest: MachineGenerationManifest<'static, 'static>,
    generation: u64,
) -> Result<Vec<u8>, M1BootSourceEncodeError> {
    let signing = SigningKey::from_bytes(&[0x53; 32]);
    let epoch = manifest.provenance_policy().epoch();
    let records = [
        synthetic_provenance_set(system.approved, epoch, &signing),
        synthetic_provenance_set(normal.approved, epoch, &signing),
    ];
    for (input, records) in [system, normal].into_iter().zip(&records) {
        for (root, record) in input.approved.roots().roots().iter().zip(records) {
            manifest
                .provenance_policy()
                .verify(record, root.package_revision_digest)
                .unwrap();
        }
    }
    let system_records: Vec<&[u8]> = records[0].iter().map(|r| r.as_slice()).collect();
    let normal_records: Vec<&[u8]> = records[1].iter().map(|r| r.as_slice()).collect();
    let bytes = |input: &NormalFixture| {
        local_bundle_from_objects(
            input.approved.roots().roots(),
            generation,
            provisioning_objects(input),
        )
    };
    let elf = crate::elf_page_template::tests::formal_fixture();
    let system_bytes = bytes(system);
    let normal_bytes = bytes(normal);
    let result = encode_approved_m1_boot_source(
        &system_bytes,
        &normal_bytes,
        &system_records,
        &normal_records,
        &elf,
        &elf,
        KernelElfBuildPolicy {
            kernel_image_bytes_object: 37,
            stack_bytes: 64 * 1024,
            page_table_bytes: 256 * 1024,
        },
        KernelElfBuildPolicy {
            kernel_image_bytes_object: 17,
            stack_bytes: 64 * 1024,
            page_table_bytes: 256 * 1024,
        },
        manifest,
        generation,
    );
    if let Some(output) = std::env::var_os("SCRIPTOS_M1_PROVISIONING_EVIDENCE_OUTPUT") {
        let digest: String = manifest
            .policy_digest()
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        let dir = std::path::PathBuf::from(output).join(format!("{generation}-{digest}"));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("system-bundle.bin"), &system_bytes).unwrap();
        std::fs::write(dir.join("normal-bundle.bin"), &normal_bytes).unwrap();
        std::fs::write(
            dir.join("manifest-catalog.bin"),
            manifest.bootstrap_catalog_binding().to_bytes(),
        )
        .unwrap();
        let mut trust = vec![0; shared::package_record::POLICY_MAX_BYTES];
        let len = manifest
            .provenance_policy()
            .write_preimage_component(&mut trust)
            .unwrap();
        std::fs::write(dir.join("manifest-trust.bin"), &trust[..len]).unwrap();
        for (side, records) in ["system", "normal"].into_iter().zip(&records) {
            for (index, record) in records.iter().enumerate() {
                std::fs::write(dir.join(format!("{side}-{index}-provenance.bin")), record).unwrap();
            }
        }
        if let Ok(source) = &result {
            std::fs::write(dir.join("approved-source.bin"), source).unwrap();
        }
        let facts = format!("generation={generation}\nmanifest_policy_digest={digest}\nepoch={epoch}\nall_13_detached_attestations_verified=true\nresult={:?}\n", result.as_ref().map(Vec::len));
        std::fs::write(dir.join("facts.txt"), facts).unwrap();
    }
    result
}

fn changed_catalogs(binding: CatalogBinding) -> [CatalogBinding; 4] {
    let mut store = binding.store_id();
    store[0] ^= 1;
    let mut object = binding.object_id();
    object[0] ^= 1;
    let mut commitment = binding.commitment();
    commitment[0] ^= 1;
    [
        CatalogBinding::new(
            store,
            binding.object_id(),
            binding.byte_length(),
            binding.commitment(),
        )
        .unwrap(),
        CatalogBinding::new(
            binding.store_id(),
            object,
            binding.byte_length(),
            binding.commitment(),
        )
        .unwrap(),
        CatalogBinding::new(
            binding.store_id(),
            binding.object_id(),
            binding.byte_length() + 1,
            binding.commitment(),
        )
        .unwrap(),
        CatalogBinding::new(
            binding.store_id(),
            binding.object_id(),
            binding.byte_length(),
            commitment,
        )
        .unwrap(),
    ]
}

#[test]
fn approved_source_rejects_manifest_catalog_component_drift() {
    let system = fixture(true, &[]);
    let normal = fixture(false, &[]);
    let topology = make_topology(system.approved, normal.approved);
    let base = machine_for(topology);
    for generation in [7, 8] {
        let bytes = provisioning_source(&system, &normal, base, generation).unwrap();
        let policy = M1BootSourcePolicy::from_manifest(base, generation).unwrap();
        M1BootSourceView::parse(&bytes, policy, &m1_boot_source_digest(&bytes)).unwrap();
    }
    for binding in changed_catalogs(base.bootstrap_catalog_binding()) {
        let manifest = provisioning_manifest(
            topology,
            binding,
            base.provenance_policy().epoch(),
            base.provenance_policy().keys(),
        );
        assert_eq!(
            provisioning_source(&system, &normal, manifest, 7),
            Err(M1BootSourceEncodeError::ApprovalMismatch),
        );
    }
}

#[test]
fn approved_source_rejects_reapproved_consumer_catalog_drift() {
    let base = crate::qemu_virt_m1_c3::manifest();
    let mut trust = vec![0; shared::package_record::POLICY_MAX_BYTES];
    let len = base
        .provenance_policy()
        .write_preimage_component(&mut trust)
        .unwrap();
    trust.truncate(len);
    for (system_side, index) in [(true, 1), (false, 1), (true, 7), (true, 8), (false, 3)] {
        for binding in changed_catalogs(base.bootstrap_catalog_binding()) {
            let startup = if index == 1 {
                crate::boot_root::encode_mm_boot_provisioning_with_source(
                    shared::system_boot::MM_ENTRY_CONTRACT_ID,
                    binding,
                    None,
                    &trust,
                )
                .unwrap()
            } else if system_side && index == 7 {
                crate::boot_root::encode_package_boot_provisioning_startup_data(
                    shared::system_boot::PACKAGE_ENTRY_CONTRACT_ID,
                    binding,
                    &trust,
                )
                .unwrap()
            } else {
                crate::boot_root::encode_assembler_boot_provisioning_startup_data(
                    shared::system_boot::ASSEMBLER_ENTRY_CONTRACT_ID,
                    binding,
                    &trust,
                )
                .unwrap()
            };
            let changed = reapproved_startup(system_side, &[(index, startup)]);
            let (system, normal) = if system_side {
                (changed, fixture(false, &[]))
            } else {
                (fixture(true, &[]), changed)
            };
            let manifest = machine_for(make_topology(system.approved, normal.approved));
            assert_eq!(
                provisioning_source(&system, &normal, manifest, 7),
                Err(M1BootSourceEncodeError::ApprovalMismatch)
            );
        }
    }
}

fn provisioning_extra_keys(
    base: MachineGenerationManifest<'static, 'static>,
) -> &'static [TrustedProvenanceKey] {
    let extra = SigningKey::from_bytes(&[0x79; 32]);
    let mut keys = base.provenance_policy().keys().to_vec();
    keys.push(TrustedProvenanceKey::from_public_key(extra.verifying_key().to_bytes()).unwrap());
    keys.sort_by_key(|key| key.key_id());
    Box::leak(keys.into_boxed_slice())
}

#[test]
fn approved_source_rejects_package_trust_drift_with_valid_detached_signatures() {
    let system = fixture(true, &[]);
    let normal = fixture(false, &[]);
    let topology = make_topology(system.approved, normal.approved);
    let base = machine_for(topology);
    for (epoch, keys) in [
        (
            base.provenance_policy().epoch() + 1,
            base.provenance_policy().keys(),
        ),
        (
            base.provenance_policy().epoch(),
            provisioning_extra_keys(base),
        ),
    ] {
        let manifest =
            provisioning_manifest(topology, base.bootstrap_catalog_binding(), epoch, keys);
        assert_eq!(
            provisioning_source(&system, &normal, manifest, 7),
            Err(M1BootSourceEncodeError::ApprovalMismatch)
        );
    }
}

#[test]
fn approved_source_rejects_assembler_trust_drift_after_full_image_reapproval() {
    let system = fixture(true, &[]);
    let normal = fixture(false, &[]);
    let base = machine_for(make_topology(system.approved, normal.approved));
    for (epoch, keys) in [
        (
            base.provenance_policy().epoch() + 1,
            base.provenance_policy().keys(),
        ),
        (
            base.provenance_policy().epoch(),
            provisioning_extra_keys(base),
        ),
    ] {
        let mut trust = vec![0; 16 + keys.len() * 64];
        trust[..8].copy_from_slice(&epoch.to_le_bytes());
        trust[8..12].copy_from_slice(&(keys.len() as u32).to_le_bytes());
        for (key, row) in keys.iter().zip(trust[16..].chunks_exact_mut(64)) {
            row[..32].copy_from_slice(&key.key_id());
            row[32..].copy_from_slice(&key.public_key());
        }
        let startup = crate::boot_root::encode_assembler_boot_provisioning_startup_data(
            shared::system_boot::ASSEMBLER_ENTRY_CONTRACT_ID,
            base.bootstrap_catalog_binding(),
            &trust,
        )
        .unwrap();
        let mm = crate::boot_root::encode_mm_boot_provisioning_with_source(
            shared::system_boot::MM_ENTRY_CONTRACT_ID,
            base.bootstrap_catalog_binding(),
            None,
            &trust,
        )
        .unwrap();
        for (system_side, index, startup) in [
            (true, 8, startup.clone()),
            (false, 3, startup),
            (true, 1, mm.clone()),
            (false, 1, mm),
        ] {
            let changed = reapproved_startup(system_side, &[(index, startup)]);
            let (system, normal) = if system_side {
                (changed, fixture(false, &[]))
            } else {
                (fixture(true, &[]), changed)
            };
            let manifest = machine_for(make_topology(system.approved, normal.approved));
            assert_eq!(
                provisioning_source(&system, &normal, manifest, 7),
                Err(M1BootSourceEncodeError::ApprovalMismatch)
            );
        }
    }
}

#[test]
fn approved_source_accepts_joint_reapproved_catalog_and_full_trust_roster() {
    let system = fixture(true, &[]);
    let normal = fixture(false, &[]);
    let base = machine_for(make_topology(system.approved, normal.approved));
    let binding = changed_catalogs(base.bootstrap_catalog_binding())[3];
    let epoch = base.provenance_policy().epoch() + 1;
    let keys = provisioning_extra_keys(base);
    let prior = provisioning_manifest(base.m1_boot_topology().unwrap(), binding, epoch, keys);
    let mut trust = vec![0; shared::package_record::POLICY_MAX_BYTES];
    let len = prior
        .provenance_policy()
        .write_preimage_component(&mut trust)
        .unwrap();
    trust.truncate(len);
    let package = crate::boot_root::encode_package_boot_provisioning_startup_data(
        shared::system_boot::PACKAGE_ENTRY_CONTRACT_ID,
        binding,
        &trust,
    )
    .unwrap();
    let assembler = crate::boot_root::encode_assembler_boot_provisioning_startup_data(
        shared::system_boot::ASSEMBLER_ENTRY_CONTRACT_ID,
        binding,
        &trust,
    )
    .unwrap();
    let mm = crate::boot_root::encode_mm_boot_provisioning_with_source(
        shared::system_boot::MM_ENTRY_CONTRACT_ID,
        binding,
        None,
        &trust,
    )
    .unwrap();
    let system = reapproved_startup(
        true,
        &[(1, mm.clone()), (7, package), (8, assembler.clone())],
    );
    let normal = reapproved_startup(false, &[(1, mm), (3, assembler)]);
    let manifest = provisioning_manifest(
        make_topology(system.approved, normal.approved),
        binding,
        epoch,
        keys,
    );
    for generation in [7, 8] {
        let bytes = provisioning_source(&system, &normal, manifest, generation).unwrap();
        let policy = M1BootSourcePolicy::from_manifest(manifest, generation).unwrap();
        M1BootSourceView::parse(&bytes, policy, &m1_boot_source_digest(&bytes)).unwrap();
    }
}
