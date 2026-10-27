//! AssemblyHead recovery and the existing assembler's runtime target associations.
//!
//! The reader must use its authenticated RawStore domain and finish each original invocation
//! before copying into private destinations. This core performs no IPC, mutation or grant
//! production. A recovered record is not an approved Assembly or a checked launch plan.
//! Runtime names are assigned only after the original checked candidate's actual persistence
//! succeeds. This owner dies with its BootRoot generation; it cannot import names from disk.

use core::convert::Infallible;
use package_native_core::native_deployment_bindings::WorkspaceSelectionProjection;
use shared::{
    blueprint_selection::ConfigurationRecord,
    dependency_forest::DependencyForest,
    native_assembly::{self, NativeAssemblyRecord},
    package_catalog_service::NodePublication,
    service_blueprint::{ServiceBlueprint, WorkspaceKind},
};

#[cfg(any(target_os = "scriptos", test))]
pub use target_owner::*;

#[cfg(any(target_os = "scriptos", test))]
mod target_owner {
    use super::*;
    use crate::{
        assembler_catalog::CollectedAssembly,
        assembler_raw::assembly::{PersistedAssembly, PersistedSelection},
    };
    use alloc::vec::Vec;
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum RuntimeError {
        Input,
        Capacity,
        Exhausted,
        CommittedIdentity,
        Target,
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum RequiredTargetsReadiness {
        Pending,
        Ready,
    }

    /// Original owner-local names for a complete immutable target, never values from RawStore.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct RuntimeTarget<'a> {
        pub reference: shared::native_action::NativeTargetReference<'a>,
        pub assembly_revision: u64,
        pub package_instance: u64,
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    struct InstanceBinding {
        index: u16,
        name: u64,
        authority: Option<shared::kernel_abi::RawHandle>,
        /// Weak assembler-local client handles returned while creating this instance's
        /// provider Endpoints, indexed in the same checked provider order.
        provider_client_endpoints: [shared::kernel_abi::RawHandle; shared::namespace::MAX_INITIAL_EXTRAS],
    }

    struct RuntimeAssembly {
        candidate: CollectedAssembly,
        revision: u64,
        instances: Vec<InstanceBinding>,
    }

    /// One original business operation. Exact Source table entries stay here until the original
    /// MM operation accepts their Move or the assembler's real D90 closes its table.
    struct RuntimeLaunch {
        operation: u64,
        revision: u64,
        instance: u64,
        authority: shared::kernel_abi::RawHandle,
        end: shared::kernel_abi::AbsoluteDeadline,
        held_end: Option<shared::kernel_abi::AbsoluteDeadline>,
        sources: Vec<Option<shared::kernel_abi::RawHandle>>,
        target: [u8; shared::native_action::TARGET_BYTES],
        startup_data: Vec<u8>,
        environment:Option<crate::environment_launch::LaunchEnvironment>,
        moved_sources: usize,
        locally_closed_sources: usize,
        creator_key: Option<u64>,
    }

    /// The selected immutable object stays tied to the first loader instance after its
    /// temporary launch custody is retired. A later next-start edit cannot retarget this view.
    #[derive(Clone, Copy)]
    struct LoaderConfiguration {
        selection_object_id: [u8; 32],
        assembly: PersistedAssembly,
        last_usable_published: bool,
        object_id: [u8; 32],
        byte_length: usize,
        payload_offset: usize,
        configuration_revision: u64,
        payload_digest: [u8; 32],
        workspace_id: u64,
        workspace_generation: u32,
        parent_limits: shared::resource_policy::ResourceLimits,
        target: [u8; shared::native_action::TARGET_BYTES],
        selector: Option<u64>,
        started: Option<(shared::kernel_abi::RawHandle, u64)>,
        handoff: bool,
        cleanup_exit: Option<u64>,
        revision: u64,
        instance: u64,
    }

    /// Authenticated by DescribeBinding while this exact invocation remains pending.
    #[derive(Clone,Copy,Debug,PartialEq,Eq)]
    pub struct UserActionController {
        pub selector:u64,pub revision:u64,pub instance:u64,
        pub origin:shared::kernel_abi::ReceivedCallerIdentity,
    }
    #[derive(Clone, Copy)]
    struct StartedLoaderNode {
        node_id: u32,
        operation: u64,
        revision: u64,
        instance: u64,
        process: shared::kernel_abi::RawHandle,
        epoch: u64,
        foreground_epoch: u64,
        observation: Option<(shared::namespace::NodeObservation, u64)>,
        cleanup_exit: Option<u64>,
        byte_peers: Option<[shared::kernel_abi::RawHandle; 2]>,
        user_action:Option<(UserActionController,u64)>,
        completion:Option<[u8;shared::completion_record::COMPLETION_RECORD_BYTES]>,
    }

    /// The sole local assembler's retained business state. Full records, source, checked related
    /// projections and their names stay together; a new Head never overwrites an old association.
    /// Grants, Process objects and leases remain in their original owners. In particular static
    /// correspondence does not establish that any old runtime object can be reused.
    pub struct RuntimeAssemblyOwner {
        store: [u8; 32],
        context: shared::kernel_abi::ProcessBootContextObservation,
        workspace_generation: u32,
        namespace_provider: shared::kernel_abi::RawHandle,
        pm_client: shared::kernel_abi::RawHandle,
        next_revision: u64,
        next_instance: u64,
        assemblies: Vec<RuntimeAssembly>,
        current: Option<usize>,
        next_launch: u64,
        launches: Vec<RuntimeLaunch>,
        loader_configuration: Option<LoaderConfiguration>,
        initial_graph: Option<Vec<u8>>,
        started_loader_nodes: Vec<StartedLoaderNode>,
        next_observation_sequence: u64,
    }

    /// One original-owner preflight, held across the real RawStore transaction. It reserves private
    /// storage before CAS, exposes no names, and exclusively borrows the owner until commit/drop.
    pub struct PreparedRuntimeAssembly<'a> {
        owner: &'a mut RuntimeAssemblyOwner,
        assembly: RuntimeAssembly,
        existing: Option<usize>,
        next_revision: u64,
        next_instance: u64,
    }

    fn configuration_declares(configuration: ConfigurationRecord<'_>, wanted: [u8; 32]) -> bool {
        let mut low = 0;
        let mut high = configuration.dependency_count();
        while low < high {
            let middle = low + (high - low) / 2;
            match configuration.object_at(middle).unwrap().cmp(&wanted) {
                core::cmp::Ordering::Less => low = middle + 1,
                core::cmp::Ordering::Greater => high = middle,
                core::cmp::Ordering::Equal => return true,
            }
        }
        false
    }

    impl RuntimeAssemblyOwner {
        pub fn namespace_provider(&self)->shared::kernel_abi::RawHandle {self.namespace_provider}
        pub fn pm_client(&self)->shared::kernel_abi::RawHandle {self.pm_client}

        /// Context comes from the actual sealed BootRoot observation and approved machine source.
        /// Construct once at Entry; there is no same-generation recovery/import of this state.
        pub fn new(
            store: [u8; 32],
            context: shared::kernel_abi::ProcessBootContextObservation,
            workspace_generation: u32,
            namespace_provider:shared::kernel_abi::RawHandle,
            pm_client:shared::kernel_abi::RawHandle,
        ) -> Result<Self, RuntimeError> {
            if store == [0; 32] || workspace_generation == 0
                || [namespace_provider,pm_client].iter().any(|handle|handle.decode().is_none_or(|parts|parts.kind!=shared::kernel_abi::HandleType::Endpoint)) {
                return Err(RuntimeError::Input);
            }
            Ok(Self {
                store,
                context,
                workspace_generation,
                namespace_provider,pm_client,
                next_revision: 1,
                next_instance: 1,
                assemblies: Vec::new(),
                current: None,
                next_launch: 1,
                launches: Vec::new(),
                loader_configuration: None,
                initial_graph: None,
                started_loader_nodes: Vec::new(),
                next_observation_sequence: 1,
            })
        }

        /// Call only with the terminal result of the same assembler's Selection journal writer.
        /// The writer already checked the configuration's exact machine loader and RawStore claim.
        pub fn retain_initial_loader_configuration(
            &mut self,
            machine: shared::boot_native_source::BootNativeSourceSelection,
            committed: PersistedSelection,
            assembly: PersistedAssembly,
        ) -> Result<(), RuntimeError> {
            if committed.object_id == [0; 32]
                || committed.configuration_object_id == [0; 32]
                || !(shared::blueprint_selection::CONFIGURATION_HEADER_BYTES
                    ..=shared::blueprint_selection::MAX_CONFIGURATION_BYTES)
                    .contains(&committed.configuration_bytes)
                || committed.payload_offset
                    < shared::blueprint_selection::CONFIGURATION_HEADER_BYTES
                || committed.payload_offset > committed.configuration_bytes
                || committed.configuration_revision == 0
                || assembly.ref_sequence == 0
                || self.loader_configuration.is_some()
                || self.initial_graph.is_some()
                || committed.payload.len()
                    != committed.configuration_bytes - committed.payload_offset
                || shared::package_manifest::object_hash(&committed.payload)
                    != committed.payload_digest
            {
                return Err(RuntimeError::Input);
            }
            let graph =
                ServiceBlueprint::parse(&committed.payload).map_err(|_| RuntimeError::Input)?;
            graph
                .check_admission(WorkspaceKind::System, machine.owner_policy().limits, |node| {
                    self.target(node.target)
                        .map(|_| ())
                        .map_err(|_| shared::service_blueprint::NodeRejection::Unauthorized)
                })
                .map_err(|_| RuntimeError::Target)?;
            let target = self.selected_target(machine)?;
            if target.reference.assembly_object_id != assembly.object_id {
                return Err(RuntimeError::CommittedIdentity);
            }
            let mut encoded = [0; shared::native_action::TARGET_BYTES];
            target.reference.encode_into(&mut encoded).map_err(|_| RuntimeError::Target)?;
            self.loader_configuration = Some(LoaderConfiguration {
                selection_object_id: committed.object_id,
                assembly,
                last_usable_published: false,
                object_id: committed.configuration_object_id,
                byte_length: committed.configuration_bytes,
                payload_offset: committed.payload_offset,
                configuration_revision: committed.configuration_revision,
                payload_digest: committed.payload_digest,
                workspace_id: machine.workspace(),
                workspace_generation: machine.workspace_generation(),
                parent_limits: machine.owner_policy().limits,
                target: encoded,
                selector: None,
                started: None,
                handoff: false,
                cleanup_exit: None,
                revision: target.assembly_revision,
                instance: target.package_instance,
            });
            self.initial_graph = Some(committed.payload);
            Ok(())
        }

        /// Resolve only a node in the graph committed for this exact, handed-off loader.
        /// The caller supplies a Kernel DescribeBinding result and a node ID, never a target.
        /// A launch still needs this owner's ordinary LA/MM/PM path and its own resources.
        pub fn selected_loader_node_target(
            &self,
            selector: u64,
            revision: u64,
            instance: u64,
            node_id: u32,
        ) -> Result<(RuntimeTarget<'_>, shared::resource_policy::ResourceLimits, &[u8]), RuntimeError> {
            let configuration = self.loader_configuration.ok_or(RuntimeError::Target)?;
            if configuration.selector != Some(selector)
                || configuration.revision != revision
                || configuration.instance != instance
                || !configuration.handoff
                || configuration.cleanup_exit.is_some()
                || self.started_loader_nodes.iter().any(|node| node.node_id == node_id)
            {
                return Err(RuntimeError::Target);
            }
            let graph = ServiceBlueprint::parse(
                self.initial_graph.as_deref().ok_or(RuntimeError::Target)?,
            )
            .map_err(|_| RuntimeError::Input)?;
            let node = (0..graph.node_count())
                .filter_map(|index| graph.node(index))
                .find(|node| node.id == node_id)
                .ok_or(RuntimeError::Target)?;
            Ok((self.target(node.target)?, node.limits, node.arguments))
        }

        /// Reserve owner storage before the first external launch effect. The node remains
        /// unpublished until the same PM Start reports its exact Started process and epoch.
        pub fn reserve_loader_node_start(&mut self, selector: u64, node_id: u32)
            -> Result<(), RuntimeError>
        {
            let configuration = self.loader_configuration.ok_or(RuntimeError::Target)?;
            if configuration.selector != Some(selector) || !configuration.handoff
                || self.started_loader_nodes.iter().any(|node| node.node_id == node_id)
            {
                return Err(RuntimeError::Target);
            }
            self.selected_loader_node_target(
                selector, configuration.revision, configuration.instance, node_id,
            )?;
            self.started_loader_nodes.try_reserve(1).map_err(|_| RuntimeError::Capacity)
        }

        /// The fixed NORMAL support service uses the original started-node/Ready association.
        /// It has no loader process or graph handoff, and retains the real PM child here.
        pub fn reserve_support_start(&mut self, reference:shared::native_action::NativeTargetReference<'_>)
            -> Result<(u64,u64),RuntimeError> {
            let target=self.target(reference)?;
            let names=(target.assembly_revision,target.package_instance);
            let user=self.assemblies.iter().find(|a|a.revision==names.0).ok_or(RuntimeError::Target)?.candidate.user_scope().is_some();
            if self.loader_configuration.is_some() || (!user&&self.started_loader_nodes.iter().any(|node|
                node.revision==names.0 && node.instance==names.1 && node.cleanup_exit.is_none())) {return Err(RuntimeError::Target);}
            self.started_loader_nodes.try_reserve(1).map_err(|_|RuntimeError::Capacity)?;
            Ok(names)
        }

        pub fn bind_started_support(&mut self,operation:u64,revision:u64,instance:u64,
            process:shared::kernel_abi::RawHandle,reply:shared::process_service::StartOrdinaryReply)
            ->Result<(),RuntimeError> {
            let epoch=reply.lifecycle_epoch().ok_or(RuntimeError::Input)?;
            let user=self.assemblies.iter().find(|a|a.revision==revision).ok_or(RuntimeError::Target)?.candidate.user_scope().is_some();
            if self.loader_configuration.is_some() || operation==0 || operation>=self.next_launch
                || reply.status()!=shared::process_service::StartOrdinaryStatus::Started
                || process.decode().is_none_or(|parts|parts.kind!=shared::kernel_abi::HandleType::Process)
                || self.launches.iter().any(|launch|launch.operation==operation)
                || !self.assemblies.iter().any(|assembly|assembly.revision==revision
                    && assembly.instances.iter().any(|binding|binding.name==instance))
                || self.started_loader_nodes.len()==self.started_loader_nodes.capacity()
                || self.started_loader_nodes.iter().any(|node|node.operation==operation
                    || node.process==process || node.epoch==epoch || (!user && node.instance==instance && node.cleanup_exit.is_none()))
            {return Err(RuntimeError::Target);}
            self.started_loader_nodes.push(StartedLoaderNode {node_id:0,operation,revision,instance,
                process,epoch,foreground_epoch:0,observation:None,cleanup_exit:None,byte_peers:None,user_action:None,completion:None});
            Ok(())
        }

        pub fn bind_started_loader_node(
            &mut self,
            selector: u64,
            node_id: u32,
            operation: u64,
            process: shared::kernel_abi::RawHandle,
            reply: shared::process_service::StartOrdinaryReply,
        ) -> Result<(), RuntimeError> {
            let epoch = reply.lifecycle_epoch().ok_or(RuntimeError::Input)?;
            let configuration = self.loader_configuration.ok_or(RuntimeError::Target)?;
            if configuration.selector != Some(selector) || !configuration.handoff
                || reply.status() != shared::process_service::StartOrdinaryStatus::Started
                || operation == 0 || operation >= self.next_launch
                || process.decode().is_none_or(|parts|
                    parts.kind != shared::kernel_abi::HandleType::Process)
                || configuration.started.is_some_and(|(loader, loader_epoch)|
                    loader == process || loader_epoch == epoch)
                || self.launches.iter().any(|launch| launch.operation == operation)
                || self.started_loader_nodes.iter().any(|node| node.node_id == node_id
                    || node.operation == operation || node.process == process || node.epoch == epoch)
                || self.started_loader_nodes.len() == self.started_loader_nodes.capacity()
            {
                return Err(RuntimeError::Target);
            }
            let (target, _, _) = self.selected_loader_node_target(
                selector, configuration.revision, configuration.instance, node_id,
            )?;
            let (revision, instance) = (target.assembly_revision, target.package_instance);
            self.started_loader_nodes.push(StartedLoaderNode {
                node_id, operation, revision, instance, process, epoch,
                foreground_epoch:0, observation: None, cleanup_exit: None, byte_peers: None,user_action:None,completion:None,
            });
            Ok(())
        }

        /// Retain the real UART channel peers on its original node start, for the Terminal
        /// handoff. Process death closes the driver ends; a completed node cannot be reused.
        pub fn bind_uart_byte_peers(&mut self, operation: u64,
            peers: [shared::kernel_abi::RawHandle; 2]) -> Result<(), RuntimeError> {
            use shared::kernel_abi::HandleType;
            if peers[0].decode().is_none_or(|parts| parts.kind != HandleType::ByteSource)
                || peers[1].decode().is_none_or(|parts| parts.kind != HandleType::ByteSink)
            { return Err(RuntimeError::Input); }
            let node = self.started_loader_nodes.iter_mut().find(|node|
                node.operation == operation && node.cleanup_exit.is_none() && node.byte_peers.is_none()
            ).ok_or(RuntimeError::Target)?;
            let assembly = self.assemblies.iter().find(|assembly| assembly.revision == node.revision)
                .ok_or(RuntimeError::Target)?;
            let binding = assembly.instances.iter().find(|binding| binding.name == node.instance)
                .ok_or(RuntimeError::Target)?;
            if assembly.candidate.launch_for_instance(binding.index)
                .is_none_or(|launch| launch.startup_contract != Some(shared::uart_driver::UART_ENTRY_CONTRACT_ID))
            { return Err(RuntimeError::Target); }
            node.byte_peers = Some(peers);
            Ok(())
        }

        /// Transfer the original UART peer custody to this exact Terminal launch. No capability
        /// is created here: StartedOrdinary retains these local handles until the existing PM
        /// Move, and freezes them with its original call on an uncertain result.
        pub fn take_uart_byte_peers_for_terminal(
            &mut self, operation: u64, selector: u64, node_id: u32,
        ) -> Result<[shared::kernel_abi::RawHandle; 2], RuntimeError> {
            if !shared::terminal_service::matches_initial_plan(self.launch_initial_plan(operation)?) {
                return Err(RuntimeError::Target);
            }
            let launch = self.launches.iter().find(|launch| launch.operation == operation)
                .ok_or(RuntimeError::Target)?;
            let (revision, instance) = (launch.revision, launch.instance);
            let configuration = self.loader_configuration.ok_or(RuntimeError::Target)?;
            let (target, _, _) = self.selected_loader_node_target(
                selector, configuration.revision, configuration.instance, node_id)?;
            if (target.assembly_revision, target.package_instance) != (revision, instance) {
                return Err(RuntimeError::Target);
            }
            let graph = ServiceBlueprint::parse(self.initial_graph.as_deref().ok_or(RuntimeError::Target)?)
                .map_err(|_| RuntimeError::Input)?;
            let mut selected = None;
            for (index, node) in self.started_loader_nodes.iter().enumerate() {
                // Runtime revisions identify this original checked source association. Neither
                // a graph ordinal nor a caller's package number can select another generation.
                if node.revision != revision || node.cleanup_exit.is_some() || node.byte_peers.is_none()
                    || !node.observation.is_some_and(|(kind, _)| kind == shared::namespace::NodeObservation::Ready)
                    || !(0..graph.dependency_count()).any(|edge| graph.dependency(edge).is_ok_and(|edge|
                        edge.dependent == node_id && edge.prerequisite == node.node_id
                            && edge.kind == shared::service_blueprint::DependencyKind::Requires))
                { continue; }
                if selected.replace(index).is_some() { return Err(RuntimeError::Target); }
            }
            self.started_loader_nodes[selected.ok_or(RuntimeError::Target)?].byte_peers.take()
                .ok_or(RuntimeError::Target)
        }

        /// Accept one Ready report from the exact child Namespace binding, after PM Started.
        /// The original owner supplies the epoch and sequence; the child supplies neither.
        pub(crate) fn record_loader_node_ready(
            &mut self, operation: u64, revision: u64, instance: u64,
        ) -> Result<(u64, u64), RuntimeError> {
            if self.loader_configuration.is_some_and(|configuration|
                configuration.cleanup_exit.is_some())
            {
                return Err(RuntimeError::Target);
            }
            let sequence = self.next_observation_sequence;
            if sequence == 0 { return Err(RuntimeError::Capacity); }
            let next = sequence.checked_add(1).ok_or(RuntimeError::Capacity)?;
            let node = self.started_loader_nodes.iter_mut().find(|node|
                node.operation == operation && node.revision == revision
                    && node.instance == instance && node.observation.is_none()
            ).ok_or(RuntimeError::Target)?;
            node.observation = Some((shared::namespace::NodeObservation::Ready, sequence));
            self.next_observation_sequence = next;
            Ok((node.epoch, sequence))
        }

        /// Consume only a PM completion already persisted and confirmed by the original
        /// Assembler. The exact process, epoch and sealed SYSTEM context bind it to this
        /// loader or one of its nodes.
        pub fn record_loader_completion(
            &mut self, completed: crate::assembler_completion::ConfirmedCompletion,
        ) -> Result<bool, RuntimeError> {
            if let Some(configuration) = self.loader_configuration.as_mut() {
                if let Some((process, epoch)) = configuration.started {
                    if epoch == completed.lifecycle_epoch
                    {
                        let context = completed.context.ok_or(RuntimeError::Target)?;
                        if completed.lifecycle_epoch != epoch || completed.exit == 0
                            || configuration.cleanup_exit.is_some()
                            || context.subject_kind != shared::kernel_abi::ReceivedSubjectKind::System
                            || context.subject_generation != configuration.revision
                            || context.package_instance != configuration.instance
                            || context.workspace != configuration.workspace_id
                            || context.workspace_generation != configuration.workspace_generation
                        { return Err(RuntimeError::Target); }
                        configuration.cleanup_exit = Some(completed.exit);
                        return Ok(true);
                    }
                }
            }
            let Some(index) = self.started_loader_nodes.iter().position(|node|
                node.epoch == completed.lifecycle_epoch
            ) else { return Ok(false); };
            let node = self.started_loader_nodes[index];
            let assembly=self.assemblies.iter().find(|a|a.revision==node.revision).ok_or(RuntimeError::Target)?;
            let context = completed.context.ok_or(RuntimeError::Target)?;
            let subject_matches=match assembly.candidate.user_scope(){
                Some(scope)=>context.subject_kind==shared::kernel_abi::ReceivedSubjectKind::User
                    &&context.subject_id==scope.user&&context.subject_generation==0,
                None=>context.subject_kind==shared::kernel_abi::ReceivedSubjectKind::System
                    &&context.subject_generation==node.revision&&context.subject_id==node.instance,
            };
            if completed.lifecycle_epoch != node.epoch || completed.exit == 0
                || node.cleanup_exit.is_some() || !subject_matches
                || context.package_instance != node.instance
                || context.workspace != self.context.system_workspace()
                || context.workspace_generation != self.workspace_generation
            { return Err(RuntimeError::Target); }
            let sequence = self.next_observation_sequence;
            let next = sequence.checked_add(1).ok_or(RuntimeError::Capacity)?;
            let kind = if completed.cause == shared::completion_record::CompletionCause::ExitDeclared
                && completed.status == 0 {
                shared::namespace::NodeObservation::Exited
            } else {
                shared::namespace::NodeObservation::Failed
            };
            let node = &mut self.started_loader_nodes[index];
            node.observation = Some((kind, sequence));
            node.cleanup_exit = Some(completed.exit);
            self.next_observation_sequence = next;
            Ok(true)
        }

        pub fn completed_user_action_process(&self,epoch:u64)->Option<shared::kernel_abi::RawHandle>{
            self.started_loader_nodes.iter().find(|node|node.epoch==epoch&&node.user_action.is_some()&&node.completion.is_some()
                &&node.process!=shared::kernel_abi::RawHandle::INVALID).map(|node|node.process)
        }
        pub fn user_action_process_closed(&mut self,epoch:u64,process:shared::kernel_abi::RawHandle)->Result<(),RuntimeError>{
            let node=self.started_loader_nodes.iter_mut().find(|node|node.epoch==epoch&&node.process==process&&node.user_action.is_some()&&node.completion.is_some()).ok_or(RuntimeError::Target)?;
            node.process=shared::kernel_abi::RawHandle::INVALID;Ok(())
        }

        /// Ready/completion come only from the original bound Namespace and confirmed PM fact.
        pub fn started_observation(&self,operation:u64)->Result<(shared::kernel_abi::RawHandle,u64,
            Option<shared::namespace::NodeObservation>,Option<u64>),RuntimeError>{
            let node=self.started_loader_nodes.iter().find(|node|node.operation==operation).ok_or(RuntimeError::Target)?;
            Ok((node.process,node.epoch,node.observation.map(|(observation,_)|observation),node.cleanup_exit))
        }

        pub fn user_foreground_epoch(&self, operation:u64)->Result<u64,RuntimeError>{
            self.started_loader_nodes.iter().find(|node|node.operation==operation)
                .map(|node|node.foreground_epoch).ok_or(RuntimeError::Target)
        }

        /// Advance only the authenticated shell controller's foreground group. The first
        /// request key is the group id; later stage keys may join only that same group.
        pub fn advance_user_foreground(&mut self,controller:UserActionController,key:u64,foreground_epoch:u64)
            ->Result<(),RuntimeError>{
            self.user_controller(controller)?;
            if foreground_epoch==0||foreground_epoch>key{return Err(RuntimeError::Target);}
            let parent=self.started_loader_nodes.iter_mut().find(|node|node.operation==controller.selector
                &&node.revision==controller.revision&&node.instance==controller.instance&&node.cleanup_exit.is_none())
                .ok_or(RuntimeError::Target)?;
            if foreground_epoch<parent.foreground_epoch
                ||(foreground_epoch>parent.foreground_epoch&&foreground_epoch!=key){return Err(RuntimeError::Target);}
            parent.foreground_epoch=foreground_epoch;
            Ok(())
        }

        /// Query one node already bound under this selected loader. An absent report is a
        /// pending observation, never inferred Ready from the PM Started process.
        pub(crate) fn observe_loader_node(
            &self, selector: u64, revision: u64, instance: u64,
            node_id: u32, child_epoch: u64,
        ) -> Result<Option<(shared::namespace::NodeObservation, u64)>, RuntimeError> {
            let configuration = self.loader_configuration.ok_or(RuntimeError::Target)?;
            if configuration.selector != Some(selector)
                || configuration.revision != revision || configuration.instance != instance
                || !configuration.handoff || node_id == 0 || child_epoch == 0
            { return Err(RuntimeError::Target); }
            let node = self.started_loader_nodes.iter().find(|node|
                node.node_id == node_id && node.epoch == child_epoch
            ).ok_or(RuntimeError::Target)?;
            Ok(node.observation)
        }

        /// Summarize required targets from the retained initial graph. Loader identity and
        /// epoch are checked against this owner's Started receipt and handoff; child epochs
        /// and observations come only from the StartedLoaderNode bindings retained here.
        pub fn initial_graph_required_targets_readiness(
            &self,
            selector: u64,
            revision: u64,
            instance: u64,
            loader_epoch: u64,
        ) -> Result<RequiredTargetsReadiness, RuntimeError> {
            let configuration = self.loader_configuration.ok_or(RuntimeError::Target)?;
            if configuration.selector != Some(selector)
                || configuration.revision != revision
                || configuration.instance != instance
                || !configuration.handoff
                || loader_epoch == 0
                || configuration.started.map(|(_, epoch)| epoch) != Some(loader_epoch)
            {
                return Err(RuntimeError::Target);
            }
            if configuration.cleanup_exit.is_some() {
                return Ok(RequiredTargetsReadiness::Pending);
            }
            let graph = ServiceBlueprint::parse(
                self.initial_graph.as_deref().ok_or(RuntimeError::Target)?,
            )
            .map_err(|_| RuntimeError::Input)?;
            // A required node also requires exact Ready facts for its transitive Requires
            // prerequisites. StartAfter carries no readiness requirement.
            let mut needed = [false; shared::service_blueprint::MAX_NODES];
            let mut queue = [0usize; shared::service_blueprint::MAX_NODES];
            let mut tail = 0;
            for index in 0..graph.node_count() {
                let node = graph.node(index).ok_or(RuntimeError::Input)?;
                if node.required_target {
                    needed[index] = true;
                    queue[tail] = index;
                    tail += 1;
                }
            }
            let mut head = 0;
            while head < tail {
                let dependent = graph.node(queue[head]).ok_or(RuntimeError::Input)?.id;
                head += 1;
                for edge_index in 0..graph.dependency_count() {
                    let edge = graph.dependency(edge_index).map_err(|_| RuntimeError::Input)?;
                    if edge.dependent != dependent
                        || edge.kind != shared::service_blueprint::DependencyKind::Requires
                    {
                        continue;
                    }
                    let prerequisite = (0..graph.node_count())
                        .find(|&index| graph.node(index).is_some_and(|node|
                            node.id == edge.prerequisite))
                        .ok_or(RuntimeError::Input)?;
                    if !needed[prerequisite] {
                        needed[prerequisite] = true;
                        queue[tail] = prerequisite;
                        tail += 1;
                    }
                }
            }
            let mut pending = false;
            for index in 0..graph.node_count() {
                if !needed[index] {
                    continue;
                }
                let node = graph.node(index).ok_or(RuntimeError::Input)?;
                let Some(started) = self.started_loader_nodes.iter()
                    .find(|started| started.node_id == node.id) else {
                    pending = true;
                    continue;
                };
                let target = self.target(node.target)?;
                if started.revision != target.assembly_revision
                    || started.instance != target.package_instance
                    || started.epoch == 0
                {
                    return Err(RuntimeError::Target);
                }
                if started.cleanup_exit.is_some() {
                    pending = true;
                    continue;
                }
                match started.observation {
                    None => pending = true,
                    Some((shared::namespace::NodeObservation::Ready, sequence)) if sequence != 0 => {}
                    Some((_, sequence)) if sequence != 0 => pending = true,
                    Some(_) => return Err(RuntimeError::Target),
                }
            }
            Ok(if pending { RequiredTargetsReadiness::Pending } else { RequiredTargetsReadiness::Ready })
        }

        /// Return the original committed identities only once every required target is Ready.
        /// The durable writer independently rechecks the selected configuration and journal.
        pub fn initial_graph_last_usable_candidate(
            &self,
        ) -> Result<Option<([u8; 32], PersistedAssembly)>, RuntimeError> {
            let configuration = self.loader_configuration.ok_or(RuntimeError::Target)?;
            if configuration.last_usable_published {
                return Ok(None);
            }
            let selector = configuration.selector.ok_or(RuntimeError::Target)?;
            let epoch = configuration.started.ok_or(RuntimeError::Target)?.1;
            match self.initial_graph_required_targets_readiness(
                selector, configuration.revision, configuration.instance, epoch,
            )? {
                RequiredTargetsReadiness::Pending => Ok(None),
                RequiredTargetsReadiness::Ready => Ok(Some((
                    configuration.selection_object_id, configuration.assembly,
                ))),
            }
        }

        pub fn record_last_usable_commit(
            &mut self,
            previous: [u8; 32],
            committed: [u8; 32],
        ) -> Result<(), RuntimeError> {
            let configuration = self.loader_configuration.as_mut().ok_or(RuntimeError::Target)?;
            if configuration.last_usable_published || previous != configuration.selection_object_id
                || committed == [0; 32]
            {
                return Err(RuntimeError::Target);
            }
            configuration.selection_object_id = committed;
            configuration.last_usable_published = true;
            Ok(())
        }

        /// Resolve a Stop only for a node this owner already bound to the exact selected
        /// loader. The requester supplies no Process capability or PM coordinator.
        pub fn selected_loader_node_stop_target(
            &self, selector: u64, revision: u64, instance: u64,
            node_id: u32, child_epoch: u64,
        ) -> Result<(u64, u64), RuntimeError> {
            let configuration = self.loader_configuration.ok_or(RuntimeError::Target)?;
            if configuration.selector != Some(selector)
                || configuration.revision != revision
                || configuration.instance != instance
                || !configuration.handoff
                || node_id == 0 || child_epoch == 0
            {
                return Err(RuntimeError::Target);
            }
            let (_, launcher_epoch) = configuration.started.ok_or(RuntimeError::Target)?;
            if !self.started_loader_nodes.iter().any(|node|
                node.node_id == node_id && node.epoch == child_epoch)
            {
                return Err(RuntimeError::Target);
            }
            Ok((launcher_epoch, child_epoch))
        }

        /// Caller has just completed current Package/trust/selection checks, the final Clock gate
        /// and MM outer clear. `reusable` must additionally prove the original associated object's
        /// current authority and lease/reclaim state in this owner generation. Its veto is applied
        /// before the original Native and cross-root sharing fixed point, so dependents lose reuse.
        /// Production Entry has no old runtime objects and supplies no reuse permission.
        pub fn prepare(
            &mut self,
            selection: shared::boot_native_source::BootNativeSourceSelection,
            candidate: CollectedAssembly,
            previous_record: Option<[u8; 32]>,
            mut reusable: impl FnMut(
                u64,
                package_native_core::native_deployment_bindings::NativeInstanceMatch,
            ) -> bool,
        ) -> Result<PreparedRuntimeAssembly<'_>, RuntimeError> {
            use package_native_core::initial_capability_bindings::DeploymentRealm;
            let record =
                NativeAssemblyRecord::parse(candidate.record()).map_err(|_| RuntimeError::Input)?;
            let projection = candidate.correspondence().ok_or(RuntimeError::Input)?;
            if record.store_id() != self.store
                || record.workspace() != self.context.system_workspace()
                || selection.workspace() != self.context.system_workspace()
                || selection.workspace_generation() != self.workspace_generation
                || match candidate.user_scope() {
                    None=>selection.check_source(candidate.source()).is_err(),
                    Some(scope)=>scope.workspace!=selection.workspace()||scope.generation!=selection.workspace_generation()
                        ||WorkspaceSelectionProjection::parse(candidate.source()).map_or(true,|source|source.owner()!=selection.owner_policy()),
                }
                || record.check_source(candidate.source()).is_err()
            {
                return Err(RuntimeError::Input);
            }
            let existing = self.assemblies.iter().position(|a| {
                NativeAssemblyRecord::parse(a.candidate.record())
                    .unwrap()
                    .raw_object_id()
                    == record.raw_object_id()
            });
            // Reuse follows the original runtime object's association, which can be an older
            // retained record. The latest persisted Head does not choose that association.
            let previous = match previous_record {
                Some(id) => Some(
                    self.assemblies
                        .iter()
                        .find(|a| {
                            NativeAssemblyRecord::parse(a.candidate.record())
                                .unwrap()
                                .raw_object_id()
                                == id
                        })
                        .ok_or(RuntimeError::Input)?,
                ),
                None => None,
            };
            let mut instances = Vec::new();
            instances
                .try_reserve_exact(projection.indices().count())
                .map_err(|_| RuntimeError::Capacity)?;
            let (revision, next_revision, next_instance) = if let Some(index) = existing {
                let old = &self.assemblies[index];
                if old.candidate != candidate {
                    return Err(RuntimeError::CommittedIdentity);
                }
                instances.extend_from_slice(&old.instances);
                (old.revision, self.next_revision, self.next_instance)
            } else {
                let next_revision = self
                    .next_revision
                    .checked_add(1)
                    .ok_or(RuntimeError::Exhausted)?;
                let matches = previous
                    .map(|old| {
                        projection.correspondence_with(
                            old.candidate.correspondence().unwrap(),
                            |pair| {
                                old.instances
                                    .iter()
                                    .find(|binding| binding.index == pair.previous)
                                    .is_some_and(|binding| reusable(binding.name, pair))
                            },
                        )
                    })
                    .unwrap_or_default();
                let mut next_instance = self.next_instance;
                for index in projection.indices() {
                    let deployment = projection.deployment(index).ok_or(RuntimeError::Input)?;
                    if deployment.workspace != self.context.system_workspace() {
                        continue;
                    }
                    if deployment.realm != candidate.user_scope().map(|scope|DeploymentRealm::User(scope.user)).unwrap_or(DeploymentRealm::System) {
                        return Err(RuntimeError::Input);
                    }
                    let name = matches
                        .iter()
                        .find(|pair| pair.current == index)
                        .map(|pair| {
                            previous
                                .unwrap()
                                .instances
                                .iter()
                                .find(|binding| binding.index == pair.previous)
                                .unwrap()
                                .name
                        });
                    let name = match name {
                        Some(name) => name,
                        None => {
                            let name = next_instance;
                            next_instance = next_instance
                                .checked_add(1)
                                .ok_or(RuntimeError::Exhausted)?;
                            name
                        }
                    };
                    instances.push(InstanceBinding {
                        index,
                        name,
                        authority: None,
                        provider_client_endpoints: [shared::kernel_abi::RawHandle::INVALID;
                            shared::namespace::MAX_INITIAL_EXTRAS],
                    });
                }
                self.assemblies
                    .try_reserve(1)
                    .map_err(|_| RuntimeError::Capacity)?;
                (self.next_revision, next_revision, next_instance)
            };
            if instances.is_empty()
                || candidate.actions().iter().any(|action| {
                    !instances
                        .iter()
                        .any(|binding| binding.index == action.instance)
                })
            {
                return Err(RuntimeError::Input);
            }
            // No counter or business association changes until actual committed identity is known.
            Ok(PreparedRuntimeAssembly {
                owner: self,
                assembly: RuntimeAssembly {
                    candidate,
                    revision,
                    instances,
                },
                existing,
                next_revision,
                next_instance,
            })
        }

        /// Build from the original fully retained Catalog and publication observations.
        /// The real imported LA must subsequently be bound and independently consumed by Kernel.
        pub fn collect_user_shell(&self,approved:shared::startup_abi::PackageBootProvisioning<'_>,
            selection:shared::boot_native_source::BootNativeSourceSelection,scope:shared::caller_user_scope::UserScope,
        )->Result<CollectedAssembly,RuntimeError>{
            let retained=&self.assemblies.get(self.current.ok_or(RuntimeError::Target)?).ok_or(RuntimeError::Target)?.candidate;
            crate::assembler_catalog::collect_user_shell(approved,selection,retained,scope).map_err(|error|
                if matches!(error,crate::assembler_catalog::Error::Capacity){RuntimeError::Capacity}else{RuntimeError::Input})
        }
        pub fn collect_user_action(&self,approved:shared::startup_abi::PackageBootProvisioning<'_>,
            selection:shared::boot_native_source::BootNativeSourceSelection,scope:shared::caller_user_scope::UserScope,name:&str,
        )->Result<CollectedAssembly,RuntimeError>{
            let retained=&self.assemblies.get(self.current.ok_or(RuntimeError::Target)?).ok_or(RuntimeError::Target)?.candidate;
            crate::assembler_catalog::collect_user_action(approved,selection,retained,scope,name).map_err(|error|
                if matches!(error,crate::assembler_catalog::Error::Capacity){RuntimeError::Capacity}else{RuntimeError::Input})
        }
        /// Both the Namespace's live Kernel binding and the complete sealed Receive origin
        /// must identify the same original Started process, never just another process's UserId.
        pub fn user_controller(&self,controller:UserActionController)->Result<(shared::caller_user_scope::UserScope,shared::kernel_abi::RawHandle,u64),RuntimeError>{
            let o=controller.origin;
            let node=self.started_loader_nodes.iter().find(|node|node.operation==controller.selector
                &&node.revision==controller.revision&&node.instance==controller.instance&&node.cleanup_exit.is_none()
                )
                .ok_or(RuntimeError::Target)?;
            let assembly=self.assemblies.iter().find(|a|a.revision==node.revision).ok_or(RuntimeError::Target)?;
            let scope=assembly.candidate.user_scope().ok_or(RuntimeError::Target)?;
            let binding=assembly.instances.iter().find(|b|b.name==node.instance).ok_or(RuntimeError::Target)?;
            if o.subject_kind!=shared::kernel_abi::ReceivedSubjectKind::User
                ||o.issuer_kind!=shared::kernel_abi::ReceivedIssuerKind::Assembler
                ||o.subject_primary!=scope.user||o.subject_role!=0||o.issuer_revision!=node.revision
                ||o.workspace_id!=scope.workspace||o.workspace_generation!=scope.generation
                ||o.package_instance_id!=node.instance {return Err(RuntimeError::Target);}
            Ok((scope,binding.authority.ok_or(RuntimeError::Target)?,node.epoch))
        }
        pub fn user_target(&self,scope:shared::caller_user_scope::UserScope,name:&str)
            ->Result<([u8;shared::native_action::TARGET_BYTES],shared::resource_policy::ResourceLimits),RuntimeError>{
            for assembly in &self.assemblies {if assembly.candidate.user_scope()!=Some(scope){continue;}
                if let Some(action)=assembly.candidate.actions().iter().find(|a|a.name==name&&a.realm==shared::native_action::DeploymentRealm::User(scope.user)){
                    let record=NativeAssemblyRecord::parse(assembly.candidate.record()).map_err(|_|RuntimeError::Input)?;
                    let reference=shared::native_action::NativeTargetReference{assembly_object_id:record.raw_object_id(),action:shared::native_action::NativeActionReference{
                        source_object_id:record.source_object_id(),realm:action.realm,name:&action.name}};
                    let mut bytes=[0;shared::native_action::TARGET_BYTES];reference.encode_into(&mut bytes).map_err(|_|RuntimeError::Input)?;
                    return Ok((bytes,assembly.candidate.launch_for_instance(action.instance).ok_or(RuntimeError::Target)?.limits));
                }
            }Err(RuntimeError::Target)
        }
        pub fn user_action_observation(&self,controller:UserActionController,operation_or_key:u64,epoch:u64)
            ->Result<Option<(u64,u64,Option<&[u8;shared::completion_record::COMPLETION_RECORD_BYTES]>)>,RuntimeError>{
            self.user_controller(controller)?;
            Ok(self.started_loader_nodes.iter().find(|node|node.user_action.is_some_and(|(c,key)|c==controller
                &&if epoch==0 {key==operation_or_key}else{node.operation==operation_or_key&&node.epoch==epoch}))
                .map(|node|(node.operation,node.epoch,node.completion.as_ref())))
        }
        pub fn bind_user_action(&mut self,operation:u64,controller:UserActionController,key:u64,foreground_epoch:u64)->Result<(),RuntimeError>{
            self.user_controller(controller)?;
            if key==0||foreground_epoch==0||self.started_loader_nodes.iter().any(|node|node.user_action==Some((controller,key))){return Err(RuntimeError::Target);}
            let parent=self.started_loader_nodes.iter().find(|node|node.operation==controller.selector
                &&node.revision==controller.revision&&node.instance==controller.instance&&node.cleanup_exit.is_none())
                .ok_or(RuntimeError::Target)?;
            if parent.foreground_epoch!=foreground_epoch{return Err(RuntimeError::Target);}
            let node=self.started_loader_nodes.iter_mut().find(|node|node.operation==operation&&node.user_action.is_none()).ok_or(RuntimeError::Target)?;
            node.foreground_epoch=foreground_epoch;node.user_action=Some((controller,key));Ok(())
        }

        pub fn user_foreground_children(&self,controller:UserActionController,operation:u64,foreground_epoch:u64)->Vec<u64>{
            self.started_loader_nodes.iter().filter(|node|node.cleanup_exit.is_none()&&node.foreground_epoch==foreground_epoch
                &&node.user_action.is_some_and(|(child_controller,_)|child_controller==controller&&controller.selector==operation))
                .map(|node|node.epoch).collect()
        }
        /// The bytes are the exact already-persisted, PM-confirmed record still in the original
        /// completion cursor. Retain only on its existing started node for repeated Observe.
        pub fn retain_completion_record(&mut self,completed:crate::assembler_completion::ConfirmedCompletion,bytes:&[u8;shared::completion_record::COMPLETION_RECORD_BYTES])->Result<(),RuntimeError>{
            let observation=shared::completion_record::CompletionRecordObservation::decode(bytes).map_err(|_|RuntimeError::Input)?;
            if observation.identity.process!=completed.process||observation.identity.exit!=completed.exit
                ||observation.termination.lifecycle_epoch!=completed.lifecycle_epoch{return Err(RuntimeError::Target);}
            if let Some(node)=self.started_loader_nodes.iter_mut().find(|node|node.epoch==completed.lifecycle_epoch){
                if node.cleanup_exit!=Some(completed.exit)||node.completion.is_some(){return Err(RuntimeError::Target);}
                node.completion=Some(*bytes);
            }Ok(())
        }
        /// Retained provider client from the original checked NORMAL support instance.
        pub fn support_client(&self,entry:shared::startup_abi::EntryContractId)->Result<shared::kernel_abi::RawHandle,RuntimeError>{
            let mut found=None;
            for assembly in &self.assemblies {if assembly.candidate.user_scope().is_some(){continue;}
                for binding in &assembly.instances {
                    let launch=assembly.candidate.launch_for_instance(binding.index).ok_or(RuntimeError::Target)?;
                    if launch.startup_contract==Some(entry)&&launch.providers.len()==1 {
                        let raw=binding.provider_client_endpoints[0];
                        if raw==shared::kernel_abi::RawHandle::INVALID {continue;}
                        if found.replace(raw).is_some(){return Err(RuntimeError::Target);}
                    }
                }
            }
            found.ok_or(RuntimeError::Target)
        }

        /// Resolve against a retained exact record, never the latest Head or a host ordinal.
        /// This returns business names only. MM/LA/Start must still consume their actual authority.
        pub fn target(
            &self,
            reference: shared::native_action::NativeTargetReference<'_>,
        ) -> Result<RuntimeTarget<'_>, RuntimeError> {
            for assembly in &self.assemblies {
                let record = NativeAssemblyRecord::parse(assembly.candidate.record()).unwrap();
                if record.raw_object_id() != reference.assembly_object_id {
                    continue;
                }
                record
                    .check_target_reference(reference)
                    .map_err(|_| RuntimeError::Target)?;
                let action = assembly
                    .candidate
                    .actions()
                    .iter()
                    .find(|action| {
                        action.realm == reference.action.realm
                            && action.name == reference.action.name
                    })
                    .ok_or(RuntimeError::Target)?;
                let binding = assembly
                    .instances
                    .iter()
                    .find(|binding| binding.index == action.instance)
                    .ok_or(RuntimeError::Target)?;
                return Ok(RuntimeTarget {
                    reference: shared::native_action::NativeTargetReference {
                        assembly_object_id: reference.assembly_object_id,
                        action: shared::native_action::NativeActionReference {
                            source_object_id: record.source_object_id(),
                            realm: action.realm,
                            name: &action.name,
                        },
                    },
                    assembly_revision: assembly.revision,
                    package_instance: binding.name,
                });
            }
            Err(RuntimeError::Target)
        }

        pub fn user_shell_target(&self,scope:shared::caller_user_scope::UserScope)->Result<([u8;shared::native_action::TARGET_BYTES],shared::resource_policy::ResourceLimits),RuntimeError>{
            let assembly=&self.assemblies[self.current.ok_or(RuntimeError::Target)?];
            if assembly.candidate.user_scope()!=Some(scope){return Err(RuntimeError::Target);}
            let record=NativeAssemblyRecord::parse(assembly.candidate.record()).map_err(|_|RuntimeError::Input)?;
            let action=assembly.candidate.actions().iter().find(|action|action.realm==shared::native_action::DeploymentRealm::User(scope.user)&&action.name=="shell").ok_or(RuntimeError::Target)?;
            let launch=assembly.candidate.launch_for_instance(action.instance).ok_or(RuntimeError::Target)?;
            let reference=shared::native_action::NativeTargetReference{assembly_object_id:record.raw_object_id(),
                action:shared::native_action::NativeActionReference{source_object_id:record.source_object_id(),realm:action.realm,name:&action.name}};
            let mut encoded=[0;shared::native_action::TARGET_BYTES];reference.encode_into(&mut encoded).map_err(|_|RuntimeError::Input)?;
            Ok((encoded,launch.limits))
        }

        pub fn selected_target(
            &self,
            selection: shared::boot_native_source::BootNativeSourceSelection,
        ) -> Result<RuntimeTarget<'_>, RuntimeError> {
            let assembly = &self.assemblies[self.current.ok_or(RuntimeError::Target)?];
            if selection.workspace_generation() != self.workspace_generation
                || selection.workspace() != self.context.system_workspace()
                || selection.check_source(assembly.candidate.source()).is_err()
            {
                return Err(RuntimeError::Target);
            }
            let record = NativeAssemblyRecord::parse(assembly.candidate.record()).unwrap();
            self.target(shared::native_action::NativeTargetReference {
                assembly_object_id: record.raw_object_id(),
                action: selection.action(),
            })
        }

        /// First-activation gate on this original owner's approved targets and real Ready facts.
        pub fn startup_required_targets_ready(&self,
            selection: shared::boot_native_source::BootNativeSourceSelection) -> Result<bool, RuntimeError> {
            if let Some(configuration) = self.loader_configuration {
                if !configuration.last_usable_published { return Ok(false); }
                let selector = configuration.selector.ok_or(RuntimeError::Target)?;
                let epoch = configuration.started.ok_or(RuntimeError::Target)?.1;
                return self.initial_graph_required_targets_readiness(selector, configuration.revision,
                    configuration.instance, epoch).map(|ready| ready == RequiredTargetsReadiness::Ready);
            }
            let assembly = self.assemblies.iter().rev().find(|assembly|
                selection.check_source(assembly.candidate.source()).is_ok()).ok_or(RuntimeError::Target)?;
            let actions = assembly.candidate.actions();
            if actions.is_empty() { return Ok(false); }
            for (index, action) in actions.iter().enumerate() {
                if actions[..index].iter().any(|prior| prior.instance == action.instance) { continue; }
                if action.realm != package_native_core::initial_capability_bindings::DeploymentRealm::System {
                    return Err(RuntimeError::Target);
                }
                let instance = assembly.instances.iter().find(|binding| binding.index == action.instance)
                    .ok_or(RuntimeError::Target)?.name;
                if !self.started_loader_nodes.iter().any(|node| node.revision == assembly.revision
                    && node.instance == instance && node.cleanup_exit.is_none()
                    && node.observation.is_some_and(|(kind, sequence)|
                        kind == shared::namespace::NodeObservation::Ready && sequence != 0)) { return Ok(false); }
            }
            Ok(true)
        }

        /// Enumerate distinct deployments in this machine-approved Source's retained checker
        /// output. The encoded target owns its name so the ordinary launch can mutate this owner.
        pub fn selected_support_target(
            &self,
            selection: shared::boot_native_source::BootNativeSourceSelection,
            ordinal: usize,
        ) -> Result<Option<([u8; shared::native_action::TARGET_BYTES], shared::resource_policy::ResourceLimits)>, RuntimeError> {
            self.selected_target(selection)?;
            let assembly = &self.assemblies[self.current.ok_or(RuntimeError::Target)?];
            let actions = assembly.candidate.actions();
            let selected = actions.iter().enumerate().filter(|(index, action)| {
                !actions[..*index].iter().any(|prior| prior.instance == action.instance)
            }).nth(ordinal);
            let Some((_, action)) = selected else { return Ok(None); };
            if action.realm != package_native_core::initial_capability_bindings::DeploymentRealm::System {
                return Err(RuntimeError::Target);
            }
            let launch = assembly.candidate.launch_for_instance(action.instance)
                .ok_or(RuntimeError::Target)?;
            let record = NativeAssemblyRecord::parse(assembly.candidate.record()).unwrap();
            let reference = shared::native_action::NativeTargetReference {
                assembly_object_id: record.raw_object_id(),
                action: shared::native_action::NativeActionReference {
                    source_object_id: record.source_object_id(), realm: action.realm, name: &action.name,
                },
            };
            self.target(reference)?;
            let mut encoded = [0; shared::native_action::TARGET_BYTES];
            reference.encode_into(&mut encoded).map_err(|_| RuntimeError::Target)?;
            Ok(Some((encoded, launch.limits)))
        }

        /// Compare a parsed initial SYSTEM configuration with the original machine-selected
        /// action and this generation's committed, checked Assembly associations. Every graph
        /// target must name an associated exact Action and be declared in the configuration's
        /// sorted object dependencies. This is read-only: it neither proves RawStore retention
        /// nor grants launch, resource reservation, or a committed Selection operation.
        pub fn check_initial_configuration_targets(
            &self,
            machine: shared::boot_native_source::BootNativeSourceSelection,
            configuration: ConfigurationRecord<'_>,
        ) -> Result<(), RuntimeError> {
            if configuration.workspace_id() != self.context.system_workspace() {
                return Err(RuntimeError::Input);
            }
            let loader = self.selected_target(machine)?;
            if configuration.loader() != loader.reference {
                return Err(RuntimeError::Target);
            }
            let graph = ServiceBlueprint::parse(configuration.payload())
                .map_err(|_| RuntimeError::Input)?;
            graph
                .check_admission(WorkspaceKind::System, machine.owner_policy().limits, |node| {
                    if self.target(node.target).is_err()
                        || !configuration_declares(configuration, node.target.assembly_object_id)
                        || !configuration_declares(
                            configuration,
                            node.target.action.source_object_id,
                        )
                    {
                        return Err(shared::service_blueprint::NodeRejection::Unauthorized);
                    }
                    Ok(())
                })
                .map_err(|_| RuntimeError::Target)
        }

        /// Retain the real exact child in its existing record/instance association. Retry must use
        /// this caller-local entry; a second child cannot replace it or remap the business names.
        pub fn bind_authority(
            &mut self,
            reference: shared::native_action::NativeTargetReference<'_>,
            authority: shared::kernel_abi::RawHandle,
        ) -> Result<(), RuntimeError> {
            if !authority
                .decode()
                .is_some_and(|parts| parts.kind == shared::kernel_abi::HandleType::LaunchAuthority)
            {
                return Err(RuntimeError::Target);
            }
            let target = self.target(reference)?;
            let (revision, name) = (target.assembly_revision, target.package_instance);
            let assembly = self
                .assemblies
                .iter_mut()
                .find(|a| a.revision == revision)
                .unwrap();
            let binding = assembly
                .instances
                .iter_mut()
                .find(|i| i.name == name)
                .unwrap();
            if binding.authority.is_some() {
                return if assembly.candidate.user_scope().is_some()&&binding.authority==Some(authority) {Ok(())}else{Err(RuntimeError::Target)};
            }
            binding.authority = Some(authority);
            Ok(())
        }

        /// Bind the exact SYSTEM issuer deadline returned by the one-time narrow operation.
        /// The launch `end` remains the short RPC bound; this lifetime is used only for the
        /// initial plan's authority scope.
        pub fn bind_system_held_end(
            &mut self,
            operation: u64,
            held_end: shared::kernel_abi::AbsoluteDeadline,
        ) -> Result<(), RuntimeError> {
            if held_end.ticks == 0
                || held_end.ticks == u64::MAX
                || held_end.clock_epoch == 0
                || !held_end.is_well_formed()
            {
                return Err(RuntimeError::Target);
            }
            let launch = self.launches.iter_mut()
                .find(|launch| launch.operation == operation)
                .ok_or(RuntimeError::Target)?;
            let assembly = self.assemblies.iter()
                .find(|assembly| assembly.revision == launch.revision)
                .ok_or(RuntimeError::Target)?;
            if assembly.candidate.user_scope().is_some()
                || held_end.clock_epoch != launch.end.clock_epoch
                || held_end.ticks < launch.end.ticks
                || launch.held_end.is_some()
            {
                return Err(RuntimeError::Target);
            }
            launch.held_end = Some(held_end);
            Ok(())
        }

        /// Reserve all local custody before the first acquisition. A repeat cannot allocate a
        /// new launch id or replace an operation that still holds its Source/MM custody.
        pub fn begin_launch(&mut self,reference:shared::native_action::NativeTargetReference<'_>,arguments:&[&str],end:shared::kernel_abi::AbsoluteDeadline)->Result<u64,RuntimeError>{self.begin_launch_inner(reference,arguments,None,end)}
        pub fn begin_launch_with_environment(&mut self,reference:shared::native_action::NativeTargetReference<'_>,arguments:&[&str],environment:crate::environment_launch::LaunchEnvironment,end:shared::kernel_abi::AbsoluteDeadline)->Result<u64,RuntimeError>{self.begin_launch_inner(reference,arguments,Some(environment),end)}
        fn begin_launch_inner(&mut self,reference:shared::native_action::NativeTargetReference<'_>,arguments:&[&str],environment:Option<crate::environment_launch::LaunchEnvironment>,end:shared::kernel_abi::AbsoluteDeadline)->Result<u64,RuntimeError>{
            if !end.is_well_formed() || end.clock_epoch == 0 {
                return Err(RuntimeError::Target);
            }
            let target = self.target(reference)?;
            let (revision, instance) = (target.assembly_revision, target.package_instance);
            if self
                .launches
                .iter()
                .any(|launch| launch.instance == instance)
            {
                return Err(RuntimeError::Target);
            }
            let assembly = self
                .assemblies
                .iter()
                .find(|a| a.revision == revision)
                .unwrap();
            let binding = assembly
                .instances
                .iter()
                .find(|i| i.name == instance)
                .unwrap();
            let selected = assembly.candidate.launch_for_instance(binding.index).ok_or(RuntimeError::Target)?;
            if selected.instance != binding.index
                || selected.sources.is_empty()
                || selected.projection.is_empty()
            {
                return Err(RuntimeError::Target);
            }
            let authority = binding.authority.ok_or(RuntimeError::Target)?;
            let contract = selected.startup_contract.ok_or(RuntimeError::Input)?;
            match(&environment,selected.environment_maximum){
                (None,0)=>{},
                (Some(input),maximum)if maximum!=0=>{
                    input.check().map_err(|_|RuntimeError::Input)?;
                    let map=shared::environment_service::check_block(input.view,&input.bytes).map_err(|_|RuntimeError::Input)?;
                    if input.bytes.len()>maximum as usize||input.view.scope.workspace!=self.context.system_workspace()||input.view.scope.generation!=self.workspace_generation||input.view.scope.clock_epoch!=end.clock_epoch||input.view.scope.expires<end.ticks||map.entries().any(|e|!selected.environment_keys.iter().any(|k|k==e.key)){return Err(RuntimeError::Input);}
                },_=>return Err(RuntimeError::Input),
            }

            let mut target_bytes = [0; shared::native_action::TARGET_BYTES];
            reference
                .encode_into(&mut target_bytes)
                .map_err(|_| RuntimeError::Target)?;
            let mut binding_argument = [0; shared::startup_abi::LOADER_BINDING_ARGUMENT_BYTES];
            let mut launch_arguments = None;
            if let Some(configuration) = self.loader_configuration {
                if configuration.target == target_bytes {
                    if configuration.selector.is_some()
                        || (configuration.revision, configuration.instance) != (revision, instance)
                    {
                        return Err(RuntimeError::Target);
                    }
                    let payload_bytes =
                        u32::try_from(configuration.byte_length - configuration.payload_offset)
                            .map_err(|_| RuntimeError::Input)?;
                    let argument = shared::startup_abi::LoaderStartBinding {
                        configuration_object_id: configuration.object_id,
                        configuration_revision: configuration.configuration_revision,
                        payload_bytes,
                        payload_digest: configuration.payload_digest,
                        workspace_id: configuration.workspace_id,
                        workspace_generation: configuration.workspace_generation,
                        loader_operation: self.next_launch,
                        parent_limits: configuration.parent_limits,
                    }
                    .encode(&mut binding_argument)
                    .ok_or(RuntimeError::Input)?;
                    let mut appended = Vec::new();
                    appended
                        .try_reserve_exact(
                            arguments.len().checked_add(1).ok_or(RuntimeError::Input)?,
                        )
                        .map_err(|_| RuntimeError::Capacity)?;
                    appended.extend_from_slice(arguments);
                    appended.push(argument);
                    launch_arguments = Some(appended);
                }
            }
            let launch_arguments = launch_arguments.as_deref().unwrap_or(arguments);
            let startup_bytes = shared::startup_abi::no_environment_startup_bytes(launch_arguments)
                .map_err(|_| RuntimeError::Input)?;
            // The immutable configuration is projected only after the original checked Source
            // exists. No ELF embeds its own SourceId or guesses callers from package names.
            let record = NativeAssemblyRecord::parse(assembly.candidate.record()).map_err(|_| RuntimeError::Input)?;
            let service_configuration = selected.service_configuration(record.source_object_id())
                .map_err(|error| if matches!(error, crate::assembler_catalog::Error::Capacity) {
                    RuntimeError::Capacity
                } else { RuntimeError::Input })?;
            let total_startup_bytes = startup_bytes.checked_add(service_configuration.len()).ok_or(RuntimeError::Input)?;
            let mut startup_data = Vec::new();
            startup_data.try_reserve_exact(total_startup_bytes).map_err(|_| RuntimeError::Capacity)?;
            startup_data.resize(total_startup_bytes, 0);
            if service_configuration.is_empty() {
                shared::startup_abi::encode_no_environment_arguments(contract, launch_arguments, &mut startup_data)
                    .map_err(|_| RuntimeError::Input)?;
            } else {
                shared::startup_abi::encode_no_environment_service_arguments(contract, launch_arguments,
                    &service_configuration, &mut startup_data).map_err(|_| RuntimeError::Input)?;
            }
            if let Some(input)=&environment{
                startup_data[12..16].copy_from_slice(&shared::startup_abi::STARTUP_DATA_FLAG_ENVIRONMENT_PRESENT.to_le_bytes());
                startup_data[56..64].copy_from_slice(&4096u64.to_le_bytes());
                startup_data[64..68].copy_from_slice(&(input.bytes.len()as u32).to_le_bytes());
                startup_data[68..70].copy_from_slice(&1u16.to_le_bytes());
                startup_data[72..80].copy_from_slice(&input.view.revision.to_le_bytes());startup_data[80..112].copy_from_slice(&input.view.object);
                shared::startup_abi::StartupDataView::parse(&startup_data).map_err(|_|RuntimeError::Input)?;
            }
            let next = self
                .next_launch
                .checked_add(1)
                .ok_or(RuntimeError::Exhausted)?;
            let mut sources = Vec::new();
            sources
                .try_reserve_exact(selected.sources.len())
                .map_err(|_| RuntimeError::Capacity)?;
            sources.resize(selected.sources.len(), None);
            self.launches
                .try_reserve(1)
                .map_err(|_| RuntimeError::Capacity)?;
            let operation = self.next_launch;
            self.launches.push(RuntimeLaunch {
                operation,
                revision,
                instance,
                authority,
                end,
                held_end: None,
                sources,
                target: target_bytes,
                startup_data,environment,
                moved_sources: 0,
                locally_closed_sources: 0,
                creator_key: None,
            });
            if let Some(configuration) = self.loader_configuration.as_mut() {
                if configuration.target == target_bytes {
                    configuration.selector = Some(operation);
                }
            }
            self.next_launch = next;
            Ok(operation)
        }

        /// Kernel DescribeBinding supplies all three exact names for the caller's Namespace.
        /// A pending or different child cannot name the selected loader's raw configuration.
        pub(crate) fn namespace_configuration_object(
            &self,
            selector: u64,
            revision: u64,
            instance: u64,
        ) -> Option<([u8; 32], usize, usize)> {
            self.loader_configuration
                .filter(|configuration| {
                    configuration.selector == Some(selector)
                        && configuration.revision == revision
                        && configuration.instance == instance
                })
                .map(|configuration| {
                    (configuration.object_id, configuration.byte_length, configuration.payload_offset)
                })
        }

        /// Bind only the selected loader's original PM Started receipt after the assembler
        /// has closed its local LaunchAuthority. This fact remains separate from business Ready.
        pub fn bind_started_loader(
            &mut self,
            operation: u64,
            process: shared::kernel_abi::RawHandle,
            reply: shared::process_service::StartOrdinaryReply,
        ) -> Result<(), RuntimeError> {
            let epoch = reply.lifecycle_epoch().ok_or(RuntimeError::Input)?;
            if reply.status() != shared::process_service::StartOrdinaryStatus::Started
                || process.decode().is_none_or(|parts| parts.kind != shared::kernel_abi::HandleType::Process)
                || self.launches.iter().any(|launch| launch.operation == operation)
            {
                return Err(RuntimeError::Input);
            }
            let configuration = self.loader_configuration.as_mut().ok_or(RuntimeError::Target)?;
            if configuration.selector != Some(operation) || configuration.started.is_some() {
                return Err(RuntimeError::Target);
            }
            configuration.started = Some((process, epoch));
            Ok(())
        }

        /// Historical exact start fact. Consumers must separately observe current lifecycle.
        pub fn loader_start_fact(&self, operation: u64) -> Option<(shared::kernel_abi::RawHandle, u64)> {
            self.loader_configuration
                .filter(|configuration| configuration.selector == Some(operation))?
                .started
        }

        /// Record only a report delivered through the selected caller's Kernel-authenticated
        /// Namespace binding. The original PM Started receipt supplies the epoch; no request
        /// field or configuration payload can supply or replace that fact. This is a minimal
        /// handoff observation, not service Ready or a durable last-usable decision.
        pub(crate) fn record_loader_handoff(
            &mut self,
            selector: u64,
            revision: u64,
            instance: u64,
        ) -> Result<u64, RuntimeError> {
            let configuration = self.loader_configuration.as_mut().ok_or(RuntimeError::Target)?;
            if configuration.selector != Some(selector)
                || configuration.revision != revision
                || configuration.instance != instance
                || configuration.cleanup_exit.is_some()
                || configuration.handoff
            {
                return Err(RuntimeError::Target);
            }
            let (_, epoch) = configuration.started.ok_or(RuntimeError::Target)?;
            configuration.handoff = true;
            Ok(epoch)
        }

        pub fn loader_handoff_epoch(&self, operation: u64) -> Option<u64> {
            let configuration = self.loader_configuration
                .filter(|configuration| configuration.selector == Some(operation) && configuration.handoff)?;
            configuration.started.map(|(_, epoch)| epoch)
        }

        pub fn launch_deadline(
            &self,
            operation: u64,
        ) -> Result<shared::kernel_abi::AbsoluteDeadline, RuntimeError> {
            self.launches
                .iter()
                .find(|l| l.operation == operation)
                .map(|l| l.end)
                .ok_or(RuntimeError::Target)
        }

        pub fn launch_source(
            &self,
            operation: u64,
            index: usize,
        ) -> Result<Option<shared::sealed_object::ContentBinding>, RuntimeError> {
            let launch = self
                .launches
                .iter()
                .find(|l| l.operation == operation)
                .ok_or(RuntimeError::Target)?;
            let assembly = self
                .assemblies
                .iter()
                .find(|a| a.revision == launch.revision)
                .unwrap();
            let binding = assembly
                .instances
                .iter()
                .find(|i| i.name == launch.instance)
                .unwrap();
            if binding.authority != Some(launch.authority) {
                return Err(RuntimeError::Target);
            }
            let selected = assembly.candidate.launch_for_instance(binding.index).ok_or(RuntimeError::Target)?;
            if index == selected.sources.len() {
                return Ok(None);
            }
            if index < launch.moved_sources {
                return Err(RuntimeError::Target);
            }
            if launch
                .sources
                .get(index)
                .ok_or(RuntimeError::Target)?
                .is_some()
            {
                return Err(RuntimeError::Target);
            }
            Ok(Some(
                *selected.sources.get(index).ok_or(RuntimeError::Target)?,
            ))
        }

        pub fn retain_source(
            &mut self,
            operation: u64,
            index: usize,
            source: shared::kernel_abi::RawHandle,
        ) -> Result<(), RuntimeError> {
            self.launch_source(operation, index)?
                .ok_or(RuntimeError::Target)?;
            if !source
                .decode()
                .is_some_and(|p| p.kind == shared::kernel_abi::HandleType::Source)
                || self
                    .launches
                    .iter()
                    .any(|l| l.sources.iter().any(|s| *s == Some(source)))
            {
                return Err(RuntimeError::Target);
            }
            let launch = self
                .launches
                .iter_mut()
                .find(|l| l.operation == operation)
                .unwrap();
            launch.sources[index] = Some(source);
            Ok(())
        }
        #[cfg(feature = "c4-memory-import")]
        pub fn ordinary_inputs(
            &self,
            operation: u64,
        ) -> Result<(&CollectedAssembly, shared::memory_service::MmOrdinaryHeader), RuntimeError>
        {
            let launch = self
                .launches
                .iter()
                .find(|l| l.operation == operation)
                .ok_or(RuntimeError::Target)?;
            let assembly = self
                .assemblies
                .iter()
                .find(|a| a.revision == launch.revision)
                .ok_or(RuntimeError::Target)?;
            let package_bytes = crate::mm_ordinary_input::package_input_length(&assembly.candidate)
                .map_err(|_| RuntimeError::Input)?;
            let header = shared::memory_service::MmOrdinaryHeader {
                caller_local_la: launch.authority,
                assembly_revision: launch.revision,
                package_instance: launch.instance,
                outer_end: launch.end,
                catalog_bytes: assembly.candidate.catalog().len() as u64,
                record_bytes: assembly.candidate.record().len() as u64,
                source_bytes: assembly.candidate.source().len() as u64,
                package_bytes: package_bytes as u64,
                startup_bytes: launch.startup_data.len() as u64,
                target: launch.target,
                startup_digest: shared::package_manifest::object_hash(&launch.startup_data),
            };
            header.validate().map_err(|_| RuntimeError::Input)?;
            Ok((&assembly.candidate, header))
        }
        pub fn launch_checked_target(&self, operation: u64) -> Result<([u8; 32], u16), RuntimeError> {
            let launch = self.launches.iter().find(|launch| launch.operation == operation).ok_or(RuntimeError::Target)?;
            let assembly = self.assemblies.iter().find(|assembly| assembly.revision == launch.revision).ok_or(RuntimeError::Target)?;
            let binding = assembly.instances.iter().find(|binding| binding.name == launch.instance).ok_or(RuntimeError::Target)?;
            if binding.authority != Some(launch.authority)
                || assembly.candidate.launch_for_instance(binding.index).is_none()
            { return Err(RuntimeError::Target); }
            let record = NativeAssemblyRecord::parse(assembly.candidate.record()).map_err(|_| RuntimeError::Input)?;
            Ok((record.source_object_id(), binding.index))
        }

        pub(crate) fn launch_caller_endpoints(&self,operation:u64)->Result<Vec<(u32,shared::kernel_abi::RawHandle)>,RuntimeError>{
            if !self.retains_launch_authority(operation)?{return Ok(Vec::new());}
            let launch=self.launches.iter().find(|l|l.operation==operation).ok_or(RuntimeError::Target)?;
            let assembly=self.assemblies.iter().find(|a|a.revision==launch.revision).ok_or(RuntimeError::Target)?;
            let binding=assembly.instances.iter().find(|b|b.name==launch.instance).ok_or(RuntimeError::Target)?;
            let selected=assembly.candidate.launch_for_instance(binding.index).ok_or(RuntimeError::Target)?;
            let mut clients=Vec::new();
            match selected.startup_contract {
                Some(entry) if entry==shared::shell_entry::ENTRY_ID=>{
                    clients.push((6,self.support_client(shared::vfs_service::ENTRY_ID)?));
                    clients.push((7,self.support_client(shared::environment_service::ENTRY_ID)?));
                },
                Some(entry) if entry==shared::file_actions::ENTRY_ID=>
                    clients.push((6,self.support_client(shared::vfs_service::ENTRY_ID)?)),
                Some(entry) if entry==shared::environment_actions::ENTRY_ID=>
                    clients.push((7,self.support_client(shared::environment_service::ENTRY_ID)?)),
                _=>return Err(RuntimeError::Target),
            }
            Ok(clients)
        }

        /// Same-checker ordinary provider metadata for this exact checked launch.
        pub(crate) fn launch_named_grants(
            &self, operation: u64,
        ) -> Result<&[(u32, shared::boot_native_source::NamedGrantSource)], RuntimeError> {
            let launch = self.launches.iter().find(|launch| launch.operation == operation)
                .ok_or(RuntimeError::Target)?;
            let assembly = self.assemblies.iter().find(|assembly| assembly.revision == launch.revision)
                .ok_or(RuntimeError::Target)?;
            let binding = assembly.instances.iter().find(|binding| binding.name == launch.instance)
                .ok_or(RuntimeError::Target)?;
            if binding.authority != Some(launch.authority) { return Err(RuntimeError::Target); }
            Ok(&assembly.candidate.launch_for_instance(binding.index)
                .ok_or(RuntimeError::Target)?.named_grants)
        }

        /// Same-checker ordinary provider metadata for this exact checked launch.
        pub(crate) fn launch_providers(
            &self,
            operation: u64,
        ) -> Result<&[crate::assembler_catalog::CollectedProvider], RuntimeError> {
            let launch = self.launches.iter().find(|launch| launch.operation == operation)
                .ok_or(RuntimeError::Target)?;
            let assembly = self.assemblies.iter().find(|assembly| assembly.revision == launch.revision)
                .ok_or(RuntimeError::Target)?;
            let binding = assembly.instances.iter().find(|binding| binding.name == launch.instance)
                .ok_or(RuntimeError::Target)?;
            if binding.authority != Some(launch.authority) { return Err(RuntimeError::Target); }
            let selected = assembly.candidate.launch_for_instance(binding.index)
                .ok_or(RuntimeError::Target)?;
            if selected.instance != binding.index
                || selected.providers.len() > shared::namespace::MAX_INITIAL_EXTRAS
            { return Err(RuntimeError::Target); }
            Ok(&selected.providers)
        }

        /// Same-checker generic ServiceClient edges for this exact checked launch.
        pub(crate) fn launch_service_clients(
            &self,
            operation: u64,
        ) -> Result<&[crate::assembler_catalog::CollectedServiceClient], RuntimeError> {
            let launch = self.launches.iter().find(|launch| launch.operation == operation)
                .ok_or(RuntimeError::Target)?;
            let assembly = self.assemblies.iter().find(|assembly| assembly.revision == launch.revision)
                .ok_or(RuntimeError::Target)?;
            let binding = assembly.instances.iter().find(|binding| binding.name == launch.instance)
                .ok_or(RuntimeError::Target)?;
            if binding.authority != Some(launch.authority) { return Err(RuntimeError::Target); }
            let selected = assembly.candidate.launch_for_instance(binding.index)
                .ok_or(RuntimeError::Target)?;
            if selected.instance != binding.index { return Err(RuntimeError::Target); }
            Ok(&selected.service_clients)
        }

        /// Store the returned client-side weak selectors against the provider's original
        /// checked instance. The real handles remain in this assembler's HandleTable.
        pub(crate) fn bind_launch_provider_client_endpoints(
            &mut self,
            operation: u64,
            selectors: &[shared::kernel_abi::RawHandle],
        ) -> Result<(), RuntimeError> {
            let (revision, instance, authority) = {
                let launch = self.launches.iter().find(|launch| launch.operation == operation)
                    .ok_or(RuntimeError::Target)?;
                (launch.revision, launch.instance, launch.authority)
            };
            let assembly = self.assemblies.iter_mut().find(|assembly| assembly.revision == revision)
                .ok_or(RuntimeError::Target)?;
            let binding = assembly.instances.iter_mut().find(|binding| binding.name == instance)
                .ok_or(RuntimeError::Target)?;
            if binding.authority != Some(authority) { return Err(RuntimeError::Target); }
            let selected = assembly.candidate.launch_for_instance(binding.index)
                .ok_or(RuntimeError::Target)?;
            if selected.providers.len() != selectors.len()
                || selectors.len() > shared::namespace::MAX_INITIAL_EXTRAS
                || binding.provider_client_endpoints.iter().any(|raw| *raw != shared::kernel_abi::RawHandle::INVALID)
                || selectors.iter().any(|raw| raw.decode().is_none_or(|parts|
                    parts.kind != shared::kernel_abi::HandleType::Endpoint))
                || selectors.iter().enumerate().any(|(index, raw)| selectors[..index].contains(raw))
            { return Err(RuntimeError::Target); }
            binding.provider_client_endpoints[..selectors.len()].copy_from_slice(selectors);
            Ok(())
        }

        /// Resolve a client edge to its provider instance and slot, then return that exact
        /// provider's retained assembler-local client selector.
        pub(crate) fn launch_service_provider_client(
            &self,
            operation: u64,
            provider_instance: u16,
            provider_slot: u32,
        ) -> Result<shared::kernel_abi::RawHandle, RuntimeError> {
            let launch = self.launches.iter().find(|launch| launch.operation == operation)
                .ok_or(RuntimeError::Target)?;
            let assembly = self.assemblies.iter().find(|assembly| assembly.revision == launch.revision)
                .ok_or(RuntimeError::Target)?;
            let caller_binding = assembly.instances.iter().find(|binding| binding.name == launch.instance)
                .ok_or(RuntimeError::Target)?;
            if caller_binding.authority != Some(launch.authority) { return Err(RuntimeError::Target); }
            let caller = assembly.candidate.launch_for_instance(caller_binding.index)
                .ok_or(RuntimeError::Target)?;
            if !caller.service_clients.iter().any(|client|
                client.provider_instance == provider_instance && client.provider_slot == provider_slot)
            { return Err(RuntimeError::Target); }
            let provider = assembly.candidate.launch_for_instance(provider_instance)
                .ok_or(RuntimeError::Target)?;
            let provider_ordinal = provider.providers.iter().position(|entry|
                entry.target_slot == provider_slot).ok_or(RuntimeError::Target)?;
            let provider_binding = assembly.instances.iter().find(|binding|
                binding.index == provider_instance).ok_or(RuntimeError::Target)?;
            let raw = *provider_binding.provider_client_endpoints.get(provider_ordinal)
                .ok_or(RuntimeError::Target)?;
            if raw.decode().is_none_or(|parts| parts.kind != shared::kernel_abi::HandleType::Endpoint) {
                return Err(RuntimeError::Target);
            }
            Ok(raw)
        }

        pub fn launch_initial_plan(&self, operation: u64) -> Result<shared::namespace::CoreInitialPlan, RuntimeError> {
            let launch = self.launches.iter().find(|launch| launch.operation == operation).ok_or(RuntimeError::Target)?;
            let assembly = self.assemblies.iter().find(|a| a.revision == launch.revision).ok_or(RuntimeError::Target)?;
            let binding = assembly.instances.iter().find(|i| i.name == launch.instance).ok_or(RuntimeError::Target)?;
            let selected = assembly.candidate.launch_for_instance(binding.index).ok_or(RuntimeError::Target)?;
            if selected.instance != binding.index || binding.authority != Some(launch.authority) {
                return Err(RuntimeError::Target);
            }
            let plan_deadline = match assembly.candidate.user_scope() {
                Some(scope) => shared::kernel_abi::AbsoluteDeadline::new(scope.expires, scope.clock_epoch),
                None => launch.held_end.ok_or(RuntimeError::Target)?,
            };
            let plan = shared::namespace::CoreInitialPlan::new(
                selected.startup_contract.ok_or(RuntimeError::Input)?,
                selected.process_self_slot, selected.namespace_slot, plan_deadline,
            ).ok_or(RuntimeError::Input)?
                .with_initial_handles(&selected.initial_extras).ok_or(RuntimeError::Input)?;
            if !shared::namespace::valid_initial_process_self_rights(selected.process_self_rights) {
                return Err(RuntimeError::Target);
            }
            let plan = if selected.process_self_rights & shared::kernel_abi::PROCESS_RIGHT_CREATE_BYTE_CHANNEL != 0 {
                plan.with_byte_channel_creation()
            } else { plan };
            let plan = if selected.process_self_rights & shared::kernel_abi::PROCESS_RIGHT_OBSERVE_NORMAL_WORKSPACE != 0 {
                plan.with_normal_workspace_observation()
            } else { plan };
            let selected_loader = self.loader_configuration
                .is_some_and(|configuration| configuration.selector == Some(operation));
            if selected_loader {
                if selected.namespace_rights != (shared::namespace::RIGHT_READ
                    | shared::namespace::RIGHT_REPORT_HANDOFF
                    | shared::namespace::RIGHT_LAUNCH_NODE
                    | shared::namespace::RIGHT_STOP_NODE
                    | shared::namespace::RIGHT_OBSERVE_NODE)
                { return Err(RuntimeError::Target); }
                Ok(plan.with_loader_control())
            } else if selected.namespace_rights == shared::namespace::RIGHT_READ {
                Ok(plan)
            } else if selected.namespace_rights == (shared::namespace::RIGHT_READ
                | shared::namespace::RIGHT_REPORT_NODE_READY) {
                Ok(plan.with_node_ready_report())
            } else {
                Err(RuntimeError::Target)
            }
        }

        /// Called only after Kernel DescribeBinding authenticated the still-pending exact
        /// Namespace Borrow. Lookup uses the retained original assembly/instance, never Head
        /// or the temporary RuntimeLaunch which is removed after LA Close/PM Started.
        pub(crate) fn read_namespace_content<'a>(
            &'a self, revision: u64, instance: u64, path: &str, offset: u64, count: usize,
        ) -> Result<(&'a [u8], bool), crate::assembler_namespace::ReadError> {
            use crate::assembler_namespace::ReadError;
            let assembly = self.assemblies.iter().find(|a| a.revision == revision).ok_or(ReadError::NotVisible)?;
            let binding = assembly.instances.iter().find(|i| i.name == instance).ok_or(ReadError::NotVisible)?;
            let selected = assembly.candidate.launch_for_instance(binding.index).ok_or(ReadError::NotVisible)?;
            if selected.instance != binding.index { return Err(ReadError::NotVisible); }
            selected.namespace.read(assembly.candidate.packages(), path, offset, count)
        }

        pub fn launch_startup_data(&self, operation: u64) -> Result<&[u8], RuntimeError> {
            self.launches.iter().find(|launch| launch.operation == operation)
                .map(|launch| launch.startup_data.as_slice()).ok_or(RuntimeError::Target)
        }
        pub fn launch_environment(&self,operation:u64)->Result<Option<&crate::environment_launch::LaunchEnvironment>,RuntimeError>{self.launches.iter().find(|l|l.operation==operation).map(|l|l.environment.as_ref()).ok_or(RuntimeError::Target)}
        pub fn ordinary_environment_closed(&mut self,operation:u64,reference:shared::kernel_abi::RawHandle)->Result<(),RuntimeError>{let input=self.launches.iter_mut().find(|l|l.operation==operation).and_then(|l|l.environment.as_mut()).ok_or(RuntimeError::Target)?;if input.reference!=reference{return Err(RuntimeError::Target);}input.reference=shared::kernel_abi::RawHandle::INVALID;Ok(())}
        pub fn ordinary_source(
            &self,
            operation: u64,
            index: usize,
        ) -> Result<Option<shared::kernel_abi::RawHandle>, RuntimeError> {
            let launch = self
                .launches
                .iter()
                .find(|l| l.operation == operation)
                .ok_or(RuntimeError::Target)?;
            if index == launch.sources.len() {
                return Ok(None);
            }
            if index != launch.moved_sources {
                return Err(RuntimeError::Target);
            }
            launch
                .sources
                .get(index)
                .copied()
                .flatten()
                .map(Some)
                .ok_or(RuntimeError::Target)
        }
        pub fn ordinary_key(&mut self, operation: u64, key: u64) -> Result<(), RuntimeError> {
            if key == 0 {
                return Err(RuntimeError::Target);
            }
            let launch = self
                .launches
                .iter_mut()
                .find(|l| l.operation == operation)
                .ok_or(RuntimeError::Target)?;
            if launch.creator_key.is_some_and(|old| old != key) {
                return Err(RuntimeError::Target);
            }
            launch.creator_key = Some(key);
            Ok(())
        }
        /// Only after the original Invocation has a known terminal and owned Close succeeded.
        pub fn ordinary_source_moved(
            &mut self,
            operation: u64,
            index: usize,
            source: shared::kernel_abi::RawHandle,
        ) -> Result<(), RuntimeError> {
            let launch = self
                .launches
                .iter_mut()
                .find(|l| l.operation == operation)
                .ok_or(RuntimeError::Target)?;
            if launch.creator_key.is_none()
                || index != launch.moved_sources
                || launch.sources.get(index).copied().flatten() != Some(source)
            {
                return Err(RuntimeError::Target);
            }
            launch.sources[index] = None;
            launch.moved_sources += 1;
            Ok(())
        }
        /// Observe the original retained identity for a held cleanup, not a newly minted key.
        pub fn ordinary_creator_key(&self, operation: u64) -> Result<Option<u64>, RuntimeError> {
            self.launches
                .iter()
                .find(|l| l.operation == operation)
                .map(|l| l.creator_key)
                .ok_or(RuntimeError::Target)
        }
        /// Find one still-owned actual Source without constructing a reference from metadata.
        pub fn ordinary_unmoved_source(
            &self,
            operation: u64,
        ) -> Result<Option<(usize, shared::kernel_abi::RawHandle)>, RuntimeError> {
            let launch = self
                .launches
                .iter()
                .find(|l| l.operation == operation)
                .ok_or(RuntimeError::Target)?;
            Ok(launch
                .sources
                .iter()
                .enumerate()
                .find_map(|(i, s)| s.map(|source| (i, source))))
        }
        /// Consume a still-local reference only after its actual typed Close is known successful.
        /// A closed local reference is recorded separately from successful Source Move custody.
        pub fn ordinary_source_closed(
            &mut self,
            operation: u64,
            index: usize,
            source: shared::kernel_abi::RawHandle,
        ) -> Result<(), RuntimeError> {
            let launch = self
                .launches
                .iter_mut()
                .find(|l| l.operation == operation)
                .ok_or(RuntimeError::Target)?;
            if launch.sources.get(index).copied().flatten() != Some(source) {
                return Err(RuntimeError::Target);
            }
            launch.sources[index] = None;
            launch.locally_closed_sources += 1;
            Ok(())
        }
        pub fn retains_launch_authority(&self,operation:u64)->Result<bool,RuntimeError>{
            let launch=self.launches.iter().find(|l|l.operation==operation).ok_or(RuntimeError::Target)?;
            Ok(self.assemblies.iter().find(|a|a.revision==launch.revision).ok_or(RuntimeError::Target)?.candidate.user_scope().is_some())
        }
        /// Retire local selectors only after MM terminal/ACK and actual child LA Close.
        pub fn ordinary_closed(
            &mut self,
            operation: u64,
            key: u64,
            authority: shared::kernel_abi::RawHandle,
        ) -> Result<(), RuntimeError> {
            let index = self
                .launches
                .iter()
                .position(|l| l.operation == operation)
                .ok_or(RuntimeError::Target)?;
            let launch = &self.launches[index];
            if launch.creator_key != Some(key)
                || launch.authority != authority
                || launch.moved_sources + launch.locally_closed_sources != launch.sources.len()
                || launch.environment.as_ref().is_some_and(|e|e.reference!=shared::kernel_abi::RawHandle::INVALID)
            {
                return Err(RuntimeError::Target);
            }
            let assembly = self
                .assemblies
                .iter_mut()
                .find(|a| a.revision == launch.revision)
                .ok_or(RuntimeError::Target)?;
            let instance = assembly
                .instances
                .iter_mut()
                .find(|i| i.name == launch.instance)
                .ok_or(RuntimeError::Target)?;
            if instance.authority != Some(authority) {
                return Err(RuntimeError::Target);
            }
            if assembly.candidate.user_scope().is_none(){instance.authority = None;}
            self.launches.remove(index);
            Ok(())
        }
    }

    /// Snapshot the canonical descriptor, use the actual machine issuer, then close only the owned
    /// temporary Buffer. Unknown results propagate to whole-generation failure; no second mint.
    ///
    /// # Safety
    /// `execute` must perform the actual current ProcessSelf/Clock/issuer calls. The target comes
    /// from this original owner's committed association; all handles are exact caller-local grants.
    #[allow(clippy::too_many_arguments)]
    pub unsafe fn narrow_system_target(
        target: RuntimeTarget<'_>,
        process_self: shared::kernel_abi::RawHandle,
        clock: shared::kernel_abi::RawHandle,
        issuer: shared::kernel_abi::RawHandle,
        request_ticks: u64,
        request_deadline: Option<shared::kernel_abi::AbsoluteDeadline>,
        draft_ceiling: u32,
        staged_ceiling: u32,
        execute: &mut impl FnMut(
            runtime_native::trap::TrapCall,
        ) -> Result<
            runtime_native::trap::KernelCallSuccess,
            runtime_native::trap::KernelCallError,
        >,
    ) -> Result<
        (
            shared::kernel_abi::RawHandle,
            shared::kernel_abi::AbsoluteDeadline,
            shared::kernel_abi::AbsoluteDeadline,
        ),
        runtime_native::trap::KernelCallError,
    > {
        use runtime_native::trap::{
            ControlBufferSnapshot, KernelCallError, SystemLaunchNarrowResult, TrapCall,
        };
        let request_end = crate::boot_invocation::deadline(clock, request_ticks, execute)?;
        let rpc_end = match request_deadline {
            Some(deadline) if deadline.clock_epoch == request_end.clock_epoch => {
                if deadline.ticks < request_end.ticks { deadline } else { request_end }
            }
            Some(_) => return Err(KernelCallError::Kernel(shared::kernel_abi::KernelStatus::ClockEpochMismatch)),
            None => request_end,
        };
        let bytes = shared::kernel_abi::SystemLaunchNarrowDescriptor {
            assembly_revision: target.assembly_revision,
            package_instance: target.package_instance,
            deadline: shared::kernel_abi::AbsoluteDeadline::new(0, 0),
            draft_ceiling,
            staged_ceiling,
        }
        .encode_buffer_descriptor()
        .map_err(KernelCallError::Kernel)?;
        let snapshot = execute(
            TrapCall::snapshot_control_buffer(
                process_self,
                bytes.as_ptr() as u64,
                bytes.len() as u64,
                rpc_end,
            )
            .map_err(KernelCallError::Kernel)?,
        )
        .and_then(|result| ControlBufferSnapshot::from_call_success(result, bytes.len() as u64))?;
        let result = execute(
            TrapCall::narrow_system_launch_authority(issuer, snapshot.handle())
                .map_err(KernelCallError::Kernel)?,
        )
        .and_then(SystemLaunchNarrowResult::from_call_success);
        execute(
            TrapCall::close_control_buffer(snapshot.handle()).map_err(KernelCallError::Kernel)?,
        )?
        .expect_empty()?;
        let result = result?;
        let held_end = result.deadline();
        if held_end.clock_epoch != rpc_end.clock_epoch {
            return Err(KernelCallError::Kernel(shared::kernel_abi::KernelStatus::ClockEpochMismatch));
        }
        let rpc_end = if held_end.ticks < rpc_end.ticks { held_end } else { rpc_end };
        Ok((result.authority(), rpc_end, held_end))
    }

    impl PreparedRuntimeAssembly<'_> {
        pub fn candidate(&self) -> &CollectedAssembly {
            &self.assembly.candidate
        }

        /// Only the original persist consumer may provide this actual committed Head fact.
        /// Failure changes neither names nor associations. Success performs no allocation/MM call.
        pub fn commit(self, persisted: PersistedAssembly) -> Result<(), RuntimeError> {
            let record = NativeAssemblyRecord::parse(self.assembly.candidate.record()).unwrap();
            if persisted.object_id != record.raw_object_id()
                || persisted.ref_sequence == 0
                || (0..record.publication_count())
                    .any(|i| record.publication(i).unwrap().ref_sequence > persisted.ref_sequence)
            {
                return Err(RuntimeError::CommittedIdentity);
            }
            if self.existing.is_none() {
                self.owner.next_revision = self.next_revision;
                self.owner.next_instance = self.next_instance;
                self.owner.assemblies.push(self.assembly);
            }
            self.owner.current = Some(self.existing.unwrap_or(self.owner.assemblies.len() - 1));
            Ok(())
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use runtime_native::trap::{KernelCallError, KernelCallSuccess, TrapCall};
        use shared::{boot_native_source::BootNativeSourceSelection, kernel_abi::*};

        fn selection() -> BootNativeSourceSelection {
            packaging::boot_native_source::qemu_system_source_fixture()
                .unwrap()
                .selection()
        }
        fn candidate(sequence: u64) -> CollectedAssembly {
            crate::assembler_catalog::tests::native_graph_candidate_with_sequence(
                None, false, sequence,
            )
            .unwrap()
            .unwrap()
        }
        fn owner() -> RuntimeAssemblyOwner {
            let c = candidate(19);
            let r = NativeAssemblyRecord::parse(c.record()).unwrap();
            RuntimeAssemblyOwner::new(
                r.store_id(),
                ProcessBootContextObservation::new(7, 11, r.workspace()).unwrap(),
                selection().workspace_generation(),
            shared::kernel_abi::RawHandle::new(7,1,shared::kernel_abi::HandleType::Endpoint).unwrap(),
                shared::system_boot::assembler_pm_start_handle(),
            )
            .unwrap()
        }
        fn reference(
            c: &CollectedAssembly,
        ) -> shared::native_action::NativeTargetReference<'static> {
            shared::native_action::NativeTargetReference {
                assembly_object_id: NativeAssemblyRecord::parse(c.record())
                    .unwrap()
                    .raw_object_id(),
                action: shared::native_action::NativeActionReference {
                    name: "run",
                    source_object_id: selection().action().source_object_id,
                    realm:
                        package_native_core::initial_capability_bindings::DeploymentRealm::System,
                },
            }
        }
        fn publish(
            owner: &mut RuntimeAssemblyOwner,
            c: CollectedAssembly,
            previous: Option<[u8; 32]>,
            reuse: bool,
        ) -> shared::native_action::NativeTargetReference<'static> {
            let r = reference(&c);
            owner
                .prepare(selection(), c, previous, |_, _| reuse)
                .unwrap()
                .commit(PersistedAssembly {
                    object_id: r.assembly_object_id,
                    ref_sequence: 1000,
                })
                .unwrap();
            r
        }
        fn names(
            owner: &RuntimeAssemblyOwner,
            r: shared::native_action::NativeTargetReference<'_>,
        ) -> (u64, u64) {
            let t = owner.target(r).unwrap();
            (t.assembly_revision, t.package_instance)
        }

        fn initial_configuration(
            workspace: u64,
            loader: shared::native_action::NativeTargetReference<'_>,
            node_target: shared::native_action::NativeTargetReference<'_>,
            kind: WorkspaceKind,
            mut dependencies: alloc::vec::Vec<[u8; 32]>,
            limits: shared::resource_policy::ResourceLimits,
        ) -> alloc::vec::Vec<u8> {
            let node = shared::service_blueprint::Node {
                id: 1,
                target: node_target,
                required_target: true,
                limits,
                arguments: &[],
            };
            let mut graph = alloc::vec![0; shared::service_blueprint::MAX_BYTES];
            let length = shared::service_blueprint::encode_into(kind, &[node], &[], &mut graph)
                .unwrap();
            dependencies.sort_unstable();
            dependencies.dedup();
            let mut output = alloc::vec![0; 2048];
            let bytes = shared::blueprint_selection::encode_configuration(
                workspace,
                1,
                loader,
                &dependencies,
                &graph[..length],
                &mut output,
            )
            .unwrap();
            output.truncate(bytes);
            output
        }

        #[test]
        fn initial_configuration_requires_machine_loader_and_every_checked_graph_target() {
            let mut owner = owner();
            let current = reference(&candidate(19));
            let dependencies = alloc::vec![
                current.assembly_object_id,
                current.action.source_object_id,
            ];
            let build = |workspace, loader, node, kind, deps, limits| {
                initial_configuration(workspace, loader, node, kind, deps, limits)
            };
            let valid = build(
                owner.context.system_workspace(),
                current,
                current,
                WorkspaceKind::System,
                dependencies.clone(),
                selection().limits(),
            );
            let parsed = ConfigurationRecord::parse(&valid).unwrap();
            assert_eq!(
                owner.check_initial_configuration_targets(selection(), parsed),
                Err(RuntimeError::Target)
            ); // Uncommitted bytes are not an owner association.
            publish(&mut owner, candidate(19), None, false);
            assert_eq!(owner.check_initial_configuration_targets(selection(), parsed), Ok(()));

            let other = publish(&mut owner, candidate(20), Some(current.assembly_object_id), false);
            publish(&mut owner, candidate(19), Some(other.assembly_object_id), false);
            let missing_dependency = build(
                owner.context.system_workspace(), current, other, WorkspaceKind::System,
                dependencies.clone(), selection().limits(),
            );
            assert_eq!(owner.check_initial_configuration_targets(
                selection(), ConfigurationRecord::parse(&missing_dependency).unwrap()),
                Err(RuntimeError::Target));
            let mut complete = dependencies.clone();
            complete.push(other.assembly_object_id);
            let complete = build(
                owner.context.system_workspace(), current, other, WorkspaceKind::System,
                complete, selection().limits(),
            );
            assert_eq!(owner.check_initial_configuration_targets(
                selection(), ConfigurationRecord::parse(&complete).unwrap()), Ok(()));

            let mut wrong_loader_dependencies = dependencies.clone();
            wrong_loader_dependencies.push(other.assembly_object_id);
            let mut over_budget = selection().owner_policy().limits;
            over_budget.virtual_pages += 1;
            for bytes in [
                build(owner.context.system_workspace() + 1, current, current,
                    WorkspaceKind::System, dependencies.clone(), selection().limits()),
                build(owner.context.system_workspace(), other, current,
                    WorkspaceKind::System, wrong_loader_dependencies, selection().limits()),
                build(owner.context.system_workspace(), current, current,
                    WorkspaceKind::Normal, dependencies.clone(), selection().limits()),
                build(owner.context.system_workspace(), current, current,
                    WorkspaceKind::System, dependencies.clone(), over_budget),
            ] {
                assert!(owner.check_initial_configuration_targets(
                    selection(), ConfigurationRecord::parse(&bytes).unwrap()).is_err());
            }
        }

        #[test]
        fn committed_identity_is_required_and_repeated_targets_keep_original_names() {
            let mut o = owner();
            let c = candidate(19);
            let r = reference(&c);
            assert_eq!(o.target(r), Err(RuntimeError::Target));
            assert_eq!(
                o.prepare(selection(), c, None, |_, _| false)
                    .unwrap()
                    .commit(PersistedAssembly {
                        object_id: [8; 32],
                        ref_sequence: 1000
                    }),
                Err(RuntimeError::CommittedIdentity)
            );
            assert!(o.assemblies.is_empty());
            assert_eq!((o.next_revision, o.next_instance), (1, 1));
            publish(&mut o, candidate(19), None, false);
            assert_eq!(names(&o, r), (1, 1));
            publish(&mut o, candidate(19), None, false);
            assert_eq!(names(&o, r), (1, 1));
            assert_eq!(o.assemblies.len(), 1);
            let mut wrong = r;
            wrong.action.source_object_id = [3; 32];
            assert_eq!(o.target(wrong), Err(RuntimeError::Target));
            wrong = r;
            wrong.action.name = "missing";
            assert_eq!(o.target(wrong), Err(RuntimeError::Target));
        }

        #[test]
        fn explicit_arguments_are_copied_once_and_cannot_replace_an_unresolved_launch() {
            let mut o = owner();
            let r = publish(&mut o, candidate(19), None, false);
            let authority = RawHandle::new(77, 1, HandleType::LaunchAuthority).unwrap();
            o.bind_authority(r, authority).unwrap();
            let end = AbsoluteDeadline::new(1000, 1);
            for arguments in [alloc::vec!["bad\0argument"], alloc::vec!["x"; 257]] {
                assert_eq!(o.begin_launch(r, &arguments, end), Err(RuntimeError::Input));
                assert_eq!(o.next_launch, 1);
                assert!(o.launches.is_empty());
            }
            let mut value = alloc::string::String::from("caller-owned");
            let operation = o.begin_launch(r, &[&value, "", "程序"], end).unwrap();
            let pointer = o.launch_startup_data(operation).unwrap().as_ptr();
            let original = o.launch_startup_data(operation).unwrap().to_vec();
            value.clear();
            let data = shared::startup_abi::StartupDataView::parse(&original).unwrap();
            assert_eq!(data.header().argv_count, 3);
            assert_eq!(data.argument(0), Ok("caller-owned"));
            assert_eq!(data.argument(1), Ok(""));
            assert_eq!(data.argument(2), Ok("程序"));
            assert_eq!(o.begin_launch(r, &["replacement"], end), Err(RuntimeError::Target));
            assert_eq!(o.launch_startup_data(operation).unwrap(), original);
            assert_eq!(o.launch_startup_data(operation).unwrap().as_ptr(), pointer);
            assert!(o.launches[0].sources.iter().all(Option::is_none));
            o.ordinary_key(operation, 21).unwrap();
            for index in 0..o.launches[0].sources.len() {
                let source = RawHandle::new(100 + index as u32, 1, HandleType::Source).unwrap();
                o.retain_source(operation, index, source).unwrap();
                o.ordinary_source_closed(operation, index, source).unwrap();
            }
            o.ordinary_closed(operation, 21, authority).unwrap();
            assert!(o.launch_startup_data(operation).is_err());
            o.bind_authority(r, authority).unwrap();
            let next = o.begin_launch(r, &["next"], end).unwrap();
            assert_eq!(next, operation + 1);
            let data = shared::startup_abi::StartupDataView::parse(o.launch_startup_data(next).unwrap()).unwrap();
            assert_eq!(data.header().argv_count, 1);
            assert_eq!(data.argument(0), Ok("next"));
        }

        #[test]
        fn committed_loader_config_is_bound_to_one_kernel_selector_after_launch_retirement() {
            let mut o = owner();
            let r = publish(&mut o, candidate(19), None, false);
            let configuration = [9; 32];
            let mut argv = [0; 32];
            let argv_length = shared::service_blueprint::encode_arguments(&["explicit"], &mut argv).unwrap();
            let mut graph = alloc::vec![0; shared::service_blueprint::MAX_BYTES];
            let graph_length = shared::service_blueprint::encode_into(
                WorkspaceKind::System,
                &[shared::service_blueprint::Node {
                    id: 7,
                    target: r,
                    required_target: true,
                    limits: selection().limits(),
                    arguments: &argv[..argv_length],
                }],
                &[],
                &mut graph,
            ).unwrap();
            graph.truncate(graph_length);
            let digest = shared::package_manifest::object_hash(&graph);
            let selected = PersistedSelection {
                object_id: [8; 32],
                configuration_object_id: configuration,
                configuration_bytes: 192 + graph.len(),
                payload_offset: 192,
                configuration_revision: 3,
                payload_digest: digest,
                payload: graph,
            };
            let mut wrong_digest = selected.clone();
            let committed_assembly = PersistedAssembly { object_id: r.assembly_object_id, ref_sequence: 1000 };
            wrong_digest.payload_digest[0] ^= 1;
            assert_eq!(o.retain_initial_loader_configuration(selection(), wrong_digest, committed_assembly), Err(RuntimeError::Input));
            let mut wrong_length = selected.clone();
            wrong_length.configuration_bytes += 1;
            assert_eq!(o.retain_initial_loader_configuration(selection(), wrong_length, committed_assembly), Err(RuntimeError::Input));
            let mut malformed_graph = selected.clone();
            malformed_graph.payload[0] ^= 1;
            malformed_graph.payload_digest = shared::package_manifest::object_hash(&malformed_graph.payload);
            assert_eq!(o.retain_initial_loader_configuration(selection(), malformed_graph, committed_assembly), Err(RuntimeError::Input));
            o.retain_initial_loader_configuration(selection(), selected, committed_assembly).unwrap();
            let authority = RawHandle::new(77, 1, HandleType::LaunchAuthority).unwrap();
            o.bind_authority(r, authority).unwrap();
            assert_eq!(
                o.begin_launch(
                    r,
                    &["x"; shared::startup_abi::STARTUP_ARG_MAX_COUNT],
                    AbsoluteDeadline::new(1000, 1),
                ),
                Err(RuntimeError::Input),
            );
            assert_eq!(o.namespace_configuration_object(1, 1, 1), None);
            let operation = o.begin_launch(r, &["custom"], AbsoluteDeadline::new(1000, 1)).unwrap();
            let startup = shared::startup_abi::StartupDataView::parse(
                o.launch_startup_data(operation).unwrap(),
            ).unwrap();
            assert_eq!(startup.header().argv_count, 2);
            assert_eq!(startup.argument(0), Ok("custom"));
            assert_eq!(
                shared::startup_abi::LoaderStartBinding::parse(startup.argument(1).unwrap()),
                Some(shared::startup_abi::LoaderStartBinding {
                    configuration_object_id: configuration,
                    configuration_revision: 3,
                    payload_bytes: graph_length as u32,
                    payload_digest: digest,
                    workspace_id: selection().workspace(),
                    workspace_generation: selection().workspace_generation(),
                    loader_operation: operation,
                    parent_limits: selection().owner_policy().limits,
                }),
            );
            assert_eq!(o.namespace_configuration_object(operation, 1, 1), Some((configuration, 192 + graph_length, 192)));
            for names in [(operation + 1, 1, 1), (operation, 2, 1), (operation, 1, 2)] {
                assert_eq!(o.namespace_configuration_object(names.0, names.1, names.2), None);
            }
            o.ordinary_key(operation, 21).unwrap();
            let process = RawHandle::new(55, 1, HandleType::Process).unwrap();
            let started = shared::process_service::StartOrdinaryReply::from_words([
                shared::process_service::StartOrdinaryStatus::Started as u64, 9,
            ]).unwrap();
            let failed = shared::process_service::StartOrdinaryReply::from_words([
                shared::process_service::StartOrdinaryStatus::TargetFailed as u64, 0,
            ]).unwrap();
            assert_eq!(o.bind_started_loader(operation, process, started), Err(RuntimeError::Input));
            assert_eq!(o.loader_start_fact(operation), None);
            assert_eq!(o.record_loader_handoff(operation, 1, 1), Err(RuntimeError::Target));
            assert_eq!(o.loader_handoff_epoch(operation), None);
            for index in 0..o.launches[0].sources.len() {
                let source = RawHandle::new(100 + index as u32, 1, HandleType::Source).unwrap();
                o.retain_source(operation, index, source).unwrap();
                o.ordinary_source_closed(operation, index, source).unwrap();
            }
            o.ordinary_closed(operation, 21, authority).unwrap();
            assert!(o.launches.is_empty());
            assert_eq!(o.bind_started_loader(operation, process, failed), Err(RuntimeError::Input));
            assert_eq!(o.bind_started_loader(operation + 1, process, started), Err(RuntimeError::Target));
            assert_eq!(o.bind_started_loader(operation, RawHandle::INVALID, started), Err(RuntimeError::Input));
            assert_eq!(o.bind_started_loader(operation, process, started), Ok(()));
            assert_eq!(o.loader_start_fact(operation), Some((process, 9)));
            assert_eq!(o.loader_start_fact(operation + 1), None);
            assert_eq!(o.bind_started_loader(operation, process, started), Err(RuntimeError::Target));
            for names in [(operation + 1, 1, 1), (operation, 2, 1), (operation, 1, 2)] {
                assert_eq!(o.record_loader_handoff(names.0, names.1, names.2), Err(RuntimeError::Target));
            }
            assert_eq!(o.loader_handoff_epoch(operation), None);
            assert!(o.selected_loader_node_target(operation, 1, 1, 7).is_err());
            assert_eq!(o.record_loader_handoff(operation, 1, 1), Ok(9));
            assert_eq!(o.loader_handoff_epoch(operation), Some(9));
            let (target, limits, arguments) = o.selected_loader_node_target(operation, 1, 1, 7).unwrap();
            assert_eq!(shared::service_blueprint::Arguments::parse(arguments).unwrap().get(0), Some("explicit"));
            assert_eq!(target.reference, r);
            assert_eq!(limits, selection().limits());
            for names in [(operation + 1, 1, 1), (operation, 2, 1), (operation, 1, 2), (operation, 1, 1)] {
                let id = if names == (operation, 1, 1) { 8 } else { 7 };
                assert!(o.selected_loader_node_target(names.0, names.1, names.2, id).is_err());
            }
            assert_eq!(o.initial_graph_required_targets_readiness(operation, 1, 1, 9),
                Ok(RequiredTargetsReadiness::Pending));
            assert_eq!(o.bind_started_loader_node(operation, 7, operation + 1, process, started),
                Err(RuntimeError::Target));
            o.reserve_loader_node_start(operation, 7).unwrap();
            let child = RawHandle::new(56, 1, HandleType::Process).unwrap();
            o.started_loader_nodes.push(StartedLoaderNode {
                node_id: 7, operation: operation + 1, revision: 1, instance: 1,
                process: child, epoch: 10, foreground_epoch:0, observation: None, cleanup_exit: None, byte_peers: None,user_action:None,completion:None,
            });
            assert_eq!(o.observe_loader_node(operation, 1, 1, 7, 10), Ok(None));
            assert_eq!(o.initial_graph_required_targets_readiness(operation, 1, 1, 8),
                Err(RuntimeError::Target));
            assert_eq!(o.initial_graph_required_targets_readiness(operation, 1, 1, 9),
                Ok(RequiredTargetsReadiness::Pending));
            assert_eq!(o.initial_graph_last_usable_candidate(), Ok(None));
            for names in [(operation + 1, 1, 1, 7, 10), (operation, 2, 1, 7, 10),
                (operation, 1, 2, 7, 10), (operation, 1, 1, 7, 11)] {
                assert_eq!(o.observe_loader_node(names.0, names.1, names.2, names.3, names.4),
                    Err(RuntimeError::Target));
            }
            assert_eq!(o.record_loader_node_ready(operation + 1, 1, 1), Ok((10, 1)));
            assert_eq!(o.observe_loader_node(operation, 1, 1, 7, 10),
                Ok(Some((shared::namespace::NodeObservation::Ready, 1))));
            assert_eq!(o.initial_graph_required_targets_readiness(operation, 1, 1, 9),
                Ok(RequiredTargetsReadiness::Ready));
            let original_graph = o.initial_graph.take().unwrap();
            let mut closure_graph = alloc::vec![0; shared::service_blueprint::MAX_BYTES];
            let closure_length = shared::service_blueprint::encode_into(
                WorkspaceKind::System,
                &[5, 6, 7].map(|id| shared::service_blueprint::Node {
                    id, target: r, required_target: id == 7,
                    limits: selection().limits(), arguments: &[],
                }),
                &[
                    shared::service_blueprint::Dependency { dependent: 7, prerequisite: 5,
                        kind: shared::service_blueprint::DependencyKind::Requires },
                    shared::service_blueprint::Dependency { dependent: 7, prerequisite: 6,
                        kind: shared::service_blueprint::DependencyKind::StartAfter },
                ],
                &mut closure_graph,
            ).unwrap();
            closure_graph.truncate(closure_length);
            o.initial_graph = Some(closure_graph);
            assert_eq!(o.initial_graph_required_targets_readiness(operation, 1, 1, 9),
                Ok(RequiredTargetsReadiness::Pending));
            o.started_loader_nodes.push(StartedLoaderNode {
                node_id: 5, operation: operation + 2, revision: 1, instance: 1,
                process: RawHandle::new(57, 1, HandleType::Process).unwrap(), epoch: 11,
                foreground_epoch:0, observation: None, cleanup_exit: None, byte_peers: None,user_action:None,completion:None,
            });
            assert_eq!(o.initial_graph_required_targets_readiness(operation, 1, 1, 9),
                Ok(RequiredTargetsReadiness::Pending));
            o.started_loader_nodes.last_mut().unwrap().observation =
                Some((shared::namespace::NodeObservation::Ready, 2));
            assert_eq!(o.initial_graph_required_targets_readiness(operation, 1, 1, 9),
                Ok(RequiredTargetsReadiness::Ready));
            o.started_loader_nodes.pop();
            o.initial_graph = Some(original_graph);
            assert_eq!(o.initial_graph_last_usable_candidate(),
                Ok(Some(([8; 32], committed_assembly))));
            let loader_identity = shared::completion_record::CompletionObjectIdentity {
                kind: HandleType::Process, slot: 55, generation: 1,
            };
            let loader_completed = crate::assembler_completion::ConfirmedCompletion {
                process: loader_identity, lifecycle_epoch: 9, exit: 76,
                cause: shared::completion_record::CompletionCause::ExitDeclared,
                status: 0,
                context: Some(shared::completion_record::CompletionContext {
                    subject_kind: shared::kernel_abi::ReceivedSubjectKind::System,
                    subject_id: 1, subject_generation: 1,
                    workspace: selection().workspace(),
                    workspace_generation: selection().workspace_generation(),
                    package_instance: 1, process: loader_identity,
                }),
            };
            assert_eq!(o.record_loader_completion(crate::assembler_completion::ConfirmedCompletion {
                lifecycle_epoch: 10, ..loader_completed
            }), Err(RuntimeError::Target));
            assert_eq!(o.initial_graph_last_usable_candidate(),
                Ok(Some(([8; 32], committed_assembly))));
            assert_eq!(o.record_loader_completion(loader_completed), Ok(true));
            assert_eq!(o.initial_graph_last_usable_candidate(), Ok(None));
            assert_eq!(o.record_loader_completion(loader_completed), Err(RuntimeError::Target));
            o.started_loader_nodes[0].observation = None;
            assert_eq!(o.record_loader_node_ready(operation + 1, 1, 1), Err(RuntimeError::Target));
            assert_eq!(o.started_loader_nodes[0].observation, None);
            o.started_loader_nodes[0].observation =
                Some((shared::namespace::NodeObservation::Ready, 1));
            o.loader_configuration.as_mut().unwrap().cleanup_exit = None;
            assert_eq!(o.record_last_usable_commit([7; 32], [9; 32]), Err(RuntimeError::Target));
            o.record_last_usable_commit([8; 32], [9; 32]).unwrap();
            assert_eq!(o.initial_graph_last_usable_candidate(), Ok(None));
            assert_eq!(o.initial_graph_required_targets_readiness(operation + 1, 1, 1, 9),
                Err(RuntimeError::Target));
            let process_identity = shared::completion_record::CompletionObjectIdentity {
                kind: HandleType::Process, slot: 56, generation: 1,
            };
            let completed = crate::assembler_completion::ConfirmedCompletion {
                process: process_identity, lifecycle_epoch: 10, exit: 77,
                cause: shared::completion_record::CompletionCause::ExitDeclared,
                status: 0,
                context: Some(shared::completion_record::CompletionContext {
                    subject_kind: shared::kernel_abi::ReceivedSubjectKind::System,
                    subject_id: 1, subject_generation: 1,
                    workspace: selection().workspace(),
                    workspace_generation: selection().workspace_generation(),
                    package_instance: 1, process: process_identity,
                }),
            };
            assert_eq!(o.record_loader_completion(crate::assembler_completion::ConfirmedCompletion {
                lifecycle_epoch: 11, ..completed
            }), Err(RuntimeError::Target));
            assert_eq!(o.record_loader_completion(completed), Ok(true));
            assert_eq!(o.observe_loader_node(operation, 1, 1, 7, 10),
                Ok(Some((shared::namespace::NodeObservation::Exited, 2))));
            assert_eq!(o.initial_graph_required_targets_readiness(operation, 1, 1, 9),
                Ok(RequiredTargetsReadiness::Pending));
            o.started_loader_nodes[0].cleanup_exit = None;
            o.started_loader_nodes[0].observation = Some((shared::namespace::NodeObservation::Failed, 3));
            assert_eq!(o.initial_graph_required_targets_readiness(operation, 1, 1, 9),
                Ok(RequiredTargetsReadiness::Pending));
            o.started_loader_nodes[0].cleanup_exit = Some(77);
            o.started_loader_nodes[0].observation = Some((shared::namespace::NodeObservation::Exited, 2));
            assert_eq!(o.record_loader_completion(completed), Err(RuntimeError::Target));
            assert_eq!(o.record_loader_node_ready(operation + 1, 1, 1), Err(RuntimeError::Target));
            assert_eq!(o.record_loader_handoff(operation, 1, 1), Err(RuntimeError::Target));
            assert_eq!(o.namespace_configuration_object(operation, 1, 1), Some((configuration, 192 + graph_length, 192)));
            o.bind_authority(r, authority).unwrap();
            assert_eq!(o.begin_launch(r, &[], AbsoluteDeadline::new(1000, 1)), Err(RuntimeError::Target));
        }

        #[test]
        fn node_ready_is_bound_to_started_child_and_once_only() {
            let mut o = owner();
            let process = RawHandle::new(55, 1, HandleType::Process).unwrap();
            o.started_loader_nodes.push(StartedLoaderNode {
                node_id: 7, operation: 12, revision: 3, instance: 4,
                process, epoch: 9, foreground_epoch:0, observation: None, cleanup_exit: None, byte_peers: None,user_action:None,completion:None,
            });
            assert_eq!(o.record_loader_node_ready(13, 3, 4), Err(RuntimeError::Target));
            assert_eq!(o.record_loader_node_ready(12, 4, 4), Err(RuntimeError::Target));
            assert_eq!(o.record_loader_node_ready(12, 3, 5), Err(RuntimeError::Target));
            assert_eq!(o.record_loader_node_ready(12, 3, 4), Ok((9, 1)));
            assert_eq!(o.record_loader_node_ready(12, 3, 4), Err(RuntimeError::Target));
            assert_eq!(o.next_observation_sequence, 2);
        }

        #[test]
        fn original_launch_retains_checked_sources_and_cannot_be_replaced_or_duplicated() {
            let mut o = owner();
            let c = candidate(19);
            let expected = c.launch().unwrap().sources.clone();
            assert!(c.launch().unwrap().projection.starts_with(b"SOSNLDP2"));
            assert!(!expected.is_empty());
            let r = publish(&mut o, c, None, false);
            assert_eq!(
                o.begin_launch(r, &[], AbsoluteDeadline::new(1000, 1)),
                Err(RuntimeError::Target)
            );
            assert_eq!(o.next_launch, 1);
            let authority = RawHandle::new(77, 1, HandleType::LaunchAuthority).unwrap();
            o.bind_authority(r, authority).unwrap();
            let operation = o.begin_launch(r, &[], AbsoluteDeadline::new(1000, 1)).unwrap();
            assert_eq!(operation, 1);
            assert_eq!(
                o.launch_deadline(operation),
                Ok(AbsoluteDeadline::new(1000, 1))
            );
            assert_eq!(
                o.begin_launch(r, &[], AbsoluteDeadline::new(1000, 1)),
                Err(RuntimeError::Target)
            );
            assert_eq!(o.next_launch, 2);
            for (index, content) in expected.iter().enumerate() {
                assert_eq!(o.launch_source(operation, index), Ok(Some(*content)));
                let wrong = RawHandle::new(100 + index as u32, 1, HandleType::Buffer).unwrap();
                assert_eq!(
                    o.retain_source(operation, index, wrong),
                    Err(RuntimeError::Target)
                );
                let source = RawHandle::new(100 + index as u32, 1, HandleType::Source).unwrap();
                o.retain_source(operation, index, source).unwrap();
                assert_eq!(o.launch_source(operation, index), Err(RuntimeError::Target));
                assert_eq!(
                    o.retain_source(operation, index, source),
                    Err(RuntimeError::Target)
                );
            }
            assert_eq!(o.launch_source(operation, expected.len()), Ok(None));
            assert_eq!(
                o.launch_source(operation, expected.len() + 1),
                Err(RuntimeError::Target)
            );
            assert_eq!(o.launch_source(operation + 1, 0), Err(RuntimeError::Target));
            let held = o.launches[0].sources.clone(); // Values only; no actual test capability owner.
            publish(&mut o, candidate(19), None, false);
            assert_eq!(o.launches.len(), 1);
            assert_eq!(o.launches[0].sources, held);
            assert_eq!(
                o.begin_launch(r, &[], AbsoluteDeadline::new(1000, 1)),
                Err(RuntimeError::Target)
            );
        }

        #[cfg(all(feature = "c4-memory-import", feature = "package-verification"))]
        include!("assembler_ordinary_tests.rs");

        #[test]
        fn ordinary_cursor_keeps_source_move_and_actual_local_close_distinct_and_rejects_key_drift()
        {
            let mut o = owner();
            let c = candidate(19);
            let r = reference(&c);
            let n = c.launch().unwrap().sources.len();
            publish(&mut o, c, None, false);
            let authority = RawHandle::new(91, 1, HandleType::LaunchAuthority).unwrap();
            o.bind_authority(r, authority).unwrap();
            let op = o.begin_launch(r, &[], AbsoluteDeadline::new(1000, 1)).unwrap();
            for index in 0..n {
                o.retain_source(
                    op,
                    index,
                    RawHandle::new(100 + index as u32, 1, HandleType::Source).unwrap(),
                )
                .unwrap();
            }
            #[cfg(feature = "c4-memory-import")]
            {
                let (assembly, header) = o.ordinary_inputs(op).unwrap();
                assert_eq!(header.target[..32], r.assembly_object_id);
                assert_eq!(header.catalog_bytes, assembly.catalog().len() as u64);
            }
            let source = o.ordinary_source(op, 0).unwrap().unwrap();
            assert_eq!(
                o.ordinary_source_moved(op, 0, source),
                Err(RuntimeError::Target)
            );
            o.ordinary_key(op, 21).unwrap();
            assert_eq!(o.ordinary_key(op, 22), Err(RuntimeError::Target));
            o.ordinary_source_moved(op, 0, source).unwrap();
            assert_eq!(o.ordinary_source(op, 0), Err(RuntimeError::Target));
            assert_eq!(
                o.ordinary_closed(op, 21, authority),
                Err(RuntimeError::Target)
            );
            while let Some((index, source)) = o.ordinary_unmoved_source(op).unwrap() {
                o.ordinary_source_closed(op, index, source).unwrap();
            }
            assert_eq!(o.launches[0].moved_sources, 1);
            assert_eq!(o.launches[0].locally_closed_sources, n - 1);
            assert_eq!(
                o.ordinary_closed(op, 22, authority),
                Err(RuntimeError::Target)
            );
            o.ordinary_closed(op, 21, authority).unwrap();
            assert!(o.launches.is_empty());
            assert!(o.assemblies[0].instances[0].authority.is_none());
        }
        #[test]
        fn current_commit_can_return_to_an_old_record_without_reassigning_it() {
            let mut o = owner();
            let a = publish(&mut o, candidate(19), None, false);
            let b = publish(&mut o, candidate(20), Some(a.assembly_object_id), false);
            assert_eq!(names(&o, a), (1, 1));
            assert_eq!(names(&o, b), (2, 2));
            publish(&mut o, candidate(19), None, false);
            let t = o.selected_target(selection()).unwrap();
            assert_eq!(t.reference, a);
            let (encoded, limits) = o.selected_support_target(selection(), 0).unwrap().unwrap();
            assert_eq!(shared::native_action::NativeTargetReference::parse(&encoded).unwrap(), a);
            assert_eq!(limits, o.assemblies[o.current.unwrap()].candidate.launch_for_instance(0).unwrap().limits);
            assert_eq!(o.selected_support_target(selection(), 1).unwrap(), None);
            assert_eq!((t.assembly_revision, t.package_instance), (1, 1));
            assert_eq!(names(&o, b), (2, 2));
            assert_eq!((o.next_revision, o.next_instance), (3, 3));
        }

        #[test]
        fn new_record_reuses_only_the_authorized_original_runtime_association() {
            let mut o = owner();
            let a = publish(&mut o, candidate(19), None, false);
            let b = publish(&mut o, candidate(20), Some(a.assembly_object_id), false);
            let c = publish(&mut o, candidate(21), Some(a.assembly_object_id), true);
            assert_eq!(names(&o, a), (1, 1));
            assert_eq!(names(&o, b), (2, 2));
            assert_eq!(names(&o, c), (3, 1));
            assert_eq!(o.assemblies.len(), 3);
            assert_eq!(o.next_instance, 3);
            assert!(o
                .prepare(selection(), candidate(22), Some([9; 32]), |_, _| true)
                .is_err());
            assert_eq!(o.assemblies.len(), 3);
            assert_eq!(o.next_revision, 4);
        }

        #[test]
        fn names_do_not_wrap_and_wrong_scope_or_unchecked_bytes_cannot_join_owner() {
            let mut o = owner();
            o.next_revision = u64::MAX;
            assert!(matches!(
                o.prepare(selection(), candidate(19), None, |_, _| false),
                Err(RuntimeError::Exhausted)
            ));
            assert!(o.assemblies.is_empty());
            assert_eq!(o.next_instance, 1);
            o.next_revision = 1;
            o.next_instance = u64::MAX;
            assert!(matches!(
                o.prepare(selection(), candidate(19), None, |_, _| false),
                Err(RuntimeError::Exhausted)
            ));
            assert_eq!(o.next_revision, 1);
            assert!(o.assemblies.is_empty());
            o.next_instance = 1;
            o.workspace_generation += 1;
            assert!(matches!(
                o.prepare(selection(), candidate(19), None, |_, _| false),
                Err(RuntimeError::Input)
            ));
            o.workspace_generation -= 1;
            let c = candidate(19);
            let unchecked = CollectedAssembly::synthetic(c.record().to_vec(), c.source().to_vec());
            assert!(matches!(
                o.prepare(selection(), unchecked, None, |_, _| false),
                Err(RuntimeError::Input)
            ));
        }

        #[test]
        fn owned_child_is_retained_once_and_retry_does_not_replace_it() {
            let mut o = owner();
            let r = publish(&mut o, candidate(19), None, false);
            let child = RawHandle::new(6, 1, HandleType::LaunchAuthority).unwrap();
            assert_eq!(
                o.bind_authority(r, RawHandle::new(6, 1, HandleType::Process).unwrap()),
                Err(RuntimeError::Target)
            );
            o.bind_authority(r, child).unwrap();
            assert_eq!(o.bind_authority(r, child), Err(RuntimeError::Target));
            publish(&mut o, candidate(19), None, false);
            assert_eq!(o.assemblies[0].instances[0].authority, Some(child));
        }

        #[test]
        fn actual_narrow_adapter_uses_canonical_snapshot_and_closes_it_on_success_or_failure() {
            let mut o = owner();
            let r = publish(&mut o, candidate(19), None, false);
            let t = o.target(r).unwrap();
            let process = RawHandle::new(0, 1, HandleType::Process).unwrap();
            let clock = RawHandle::new(1, 1, HandleType::Clock).unwrap();
            let issuer = RawHandle::new(5, 1, HandleType::LaunchAuthority).unwrap();
            let snapshot = RawHandle::new(6, 1, HandleType::Buffer).unwrap();
            let child = RawHandle::new(7, 1, HandleType::LaunchAuthority).unwrap();
            for (bound, request_end) in [(None, 1000), (Some(AbsoluteDeadline::new(800, 1)), 800)] {
            for fail_at in [None, Some(0), Some(1), Some(2), Some(3)] {
                let held_end = AbsoluteDeadline::new(if request_end == 800 { 500 } else { 5000 }, 1);
                let expected_rpc_end = if held_end.ticks < request_end { held_end } else { AbsoluteDeadline::new(request_end, 1) };
                let mut calls = 0;
                let result = unsafe {
                    narrow_system_target(t, process, clock, issuer, 900, bound, 1, 2, &mut |call| {
                        let index = calls;
                        calls += 1;
                        match index {
                            0 => assert_eq!(call, TrapCall::clock_now(clock).unwrap()),
                            1 => {
                                let DecodedKernelRequest::CapInvoke(cap) =
                                    decode_request(call.call() as u64, call.words()).unwrap()
                                else {
                                    panic!()
                                };
                                let bytes = core::slice::from_raw_parts(
                                    cap.inline_words[0] as *const u8,
                                    cap.inline_words[1] as usize,
                                );
                                assert_eq!(
                                    bytes,
                                    SystemLaunchNarrowDescriptor {
                                        assembly_revision: 1,
                                        package_instance: 1,
                                        deadline: AbsoluteDeadline::new(0, 0),
                                        draft_ceiling: 1,
                                        staged_ceiling: 2
                                    }
                                    .encode_buffer_descriptor()
                                    .unwrap()
                                );
                                assert_eq!(cap.target, process);
                                assert_eq!(cap.deadline, AbsoluteDeadline::new(request_end, 1));
                            }
                            2 => assert_eq!(
                                call,
                                TrapCall::narrow_system_launch_authority(issuer, snapshot).unwrap()
                            ),
                            3 => {
                                assert_eq!(call, TrapCall::close_control_buffer(snapshot).unwrap())
                            }
                            _ => panic!("unexpected retry"),
                        }
                        if fail_at == Some(index) {
                            return Err(KernelCallError::Kernel(KernelStatus::OperationDenied));
                        }
                        Ok(KernelCallSuccess {
                            words: match index {
                                0 => [100, 1, 0],
                                1 => [snapshot.raw(), 80, 0],
                                2 => [child.raw(), held_end.ticks, held_end.clock_epoch as u64],
                                3 => [0, 0, 0],
                                _ => unreachable!(),
                            },
                        })
                    })
                };
                if fail_at.is_none() {
                    assert_eq!(result, Ok((child, expected_rpc_end, held_end)));
                } else {
                    assert!(result.is_err());
                }
                assert_eq!(
                    calls,
                    match fail_at {
                        Some(0) => 1,
                        Some(1) => 2,
                        _ => 4,
                    }
                );
            }
            }
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum Error<E = Infallible> {
    Input,
    Read(E),
    Length,
    Identity,
    Record(native_assembly::Error),
    Selection,
    Publication,
}

/// Exact persisted byte/Ref facts, not publication approval or runtime identity.
pub struct RecoveredAssembly<'a> {
    pub object_id: [u8; 32],
    pub ref_sequence: u64,
    pub record: NativeAssemblyRecord<'a>,
    pub source: &'a [u8],
    pub selection: WorkspaceSelectionProjection<'a>,
}

/// Recover the actual AssemblyHead and its complete record/source. `expected_store` and
/// `workspace` come from the independent local context; `store`/`anchor` and `head` are actual
/// authenticated RawStore observations. Absence does not read or change either destination.
/// A reader failure or corrupt object is never absence. All reads must return complete private
/// copies; no returned borrow may point into a provider's transferred owner window.
#[allow(clippy::too_many_arguments)]
pub fn recover<'a, E>(
    expected_store: [u8; 32],
    workspace: u64,
    store: [u8; 32],
    anchor: u64,
    head: Result<Option<([u8; 32], u64)>, E>,
    record_destination: &'a mut [u8],
    source_destination: &'a mut [u8],
    mut read_object: impl FnMut([u8; 32], &mut [u8]) -> Result<(u64, usize), E>,
) -> Result<Option<RecoveredAssembly<'a>>, Error<E>> {
    let head = head.map_err(Error::Read)?;
    if expected_store == [0; 32]
        || expected_store != store
        || workspace == 0
        || anchor == 0
        || anchor == u64::MAX
        || !crate::assembler_preparation::valid_ref(head, anchor)
    {
        return Err(Error::Input);
    }
    let Some((object_id, ref_sequence)) = head else {
        return Ok(None);
    };
    if record_destination.len() < native_assembly::HEADER_BYTES {
        return Err(Error::Input);
    }
    let (total, copied) = read_object(object_id, record_destination).map_err(Error::Read)?;
    if total < native_assembly::HEADER_BYTES as u64
        || total > native_assembly::MAX_BYTES as u64
        || copied as u64 != total
        || copied > record_destination.len()
    {
        return Err(Error::Length);
    }
    let record =
        NativeAssemblyRecord::parse(&record_destination[..copied]).map_err(Error::Record)?;
    if record.raw_object_id() != object_id
        || record.store_id() != store
        || record.workspace() != workspace
    {
        return Err(Error::Identity);
    }
    if (0..record.publication_count())
        .any(|index| record.publication(index).unwrap().ref_sequence > ref_sequence)
    {
        return Err(Error::Publication);
    }
    if (source_destination.len() as u64) < record.source_bytes() {
        return Err(Error::Input);
    }
    let (total, copied) =
        read_object(record.source_object_id(), source_destination).map_err(Error::Read)?;
    if total != record.source_bytes() || copied as u64 != total || copied > source_destination.len()
    {
        return Err(Error::Length);
    }
    let source = &source_destination[..copied];
    check_record_source(record, source)?;
    let selection = WorkspaceSelectionProjection::parse(source).map_err(|_| Error::Selection)?;
    Ok(Some(RecoveredAssembly {
        object_id,
        ref_sequence,
        record,
        source,
        selection,
    }))
}

/// Check original immutable record/source correspondence, without inventing a Head observation.
/// The Native adapter also uses this after authenticating each historical business Ref/claim.
pub(crate) fn check_record_source<'a, E>(
    record: NativeAssemblyRecord<'_>,
    source: &'a [u8],
) -> Result<DependencyForest<'a>, Error<E>> {
    record.check_source(source).map_err(Error::Record)?;
    let (owner, _) = shared::workspace_policy::WorkspacePolicy::parse_prefix(&source[8..])
        .map_err(|_| Error::Selection)?;
    if owner.workspace != record.workspace() {
        return Err(Error::Identity);
    }
    let (_, forest) =
        WorkspaceSelectionProjection::validate_forest(source).map_err(|_| Error::Selection)?;
    // This checks the complete distinct revision set, preserving duplicate forest nodes.
    // It does not authenticate the publication rows or reconstruct checked deployments.
    for index in 0..record.publication_count() {
        let revision = record.publication(index).unwrap().revision;
        if !(0..forest.node_count()).any(|i| forest.node(i).unwrap().revision() == revision) {
            return Err(Error::Publication);
        }
    }
    for index in 0..forest.node_count() {
        let revision = forest.node(index).unwrap().revision();
        if !(0..record.publication_count())
            .any(|i| record.publication(i).unwrap().revision == revision)
        {
            return Err(Error::Publication);
        }
    }
    Ok(forest)
}

/// Compare every source revision with the original local Package owner's current exact
/// publications. The caller supplies an independently checked catalog observation and its
/// StoreId; matching fields alone authenticate neither a provider nor current provenance.
/// Catalog order may differ from source order and may include unselected revisions. All
/// observations of a selected revision must agree, so a good duplicate cannot hide a bad one.
pub fn check_publications(
    recovered: &RecoveredAssembly<'_>,
    package_store: [u8; 32],
    publications: &[NodePublication],
) -> Result<(), Error> {
    if package_store != recovered.record.store_id()
        || publications.len() > shared::dependency_forest::MAX_NODES
    {
        return Err(Error::Input);
    }
    for index in 0..recovered.record.publication_count() {
        let expected = recovered.record.publication(index).unwrap();
        let mut found = false;
        for publication in publications {
            if publication.revision == expected.revision {
                if *publication != expected {
                    return Err(Error::Publication);
                }
                found = true;
            }
        }
        if !found {
            return Err(Error::Publication);
        }
    }
    Ok(())
}

#[cfg(test)]
#[path = "assembly_runtime_tests.rs"]
mod tests;
