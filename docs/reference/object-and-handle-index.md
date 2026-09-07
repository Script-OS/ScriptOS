# 对象与 handle 索引

| handle / 对象 | 权威位置 |
|---|---|
| RawHandle（slot, generation, type） | `interfaces/kernel-abi/native-abi-v6.1.md` §3 |
| AuditStream | `interfaces/kernel-abi/native-abi-v6.1.md` AuditStream v1；`decisions/D131-startup-audit-collection.md` |
| EndpointHandle / InvocationHandle / ReplyHandle | `architecture/kernel/ipc.md` §2.16.3 |
| BufferHandle / SharedRegionHandle | `architecture/kernel/ipc.md` §2.16.9 |
| DirectoryHandle / NamespaceHandle / ResolutionRoot | `architecture/system-services/filesystem-and-namespace.md` §2.13.5 |
| ActionHandle | `architecture/system-model/object-and-identity-model.md` §2.7；`architecture/foundations/authority-and-trust.md` §2.11.2 |
| SealedObjectHandle | `architecture/storage/immutable-package-store.md` §2.12.3 |
| DataGrant | `architecture/system-model/capability-model.md` §2.4；`architecture/workspace/app-deps-safe-data.md` §2.13.3 |
| LaunchAuthority / StartPermit | `architecture/execution/startup-and-exit.md` §2.18.3；`decisions/D113-startcommit-wire.md` |
| FaultPermit / PagerBinding / FaultReplyHandle | `architecture/system-services/memory-service.md` §2.19.6–8 |
| BootRoleLease | `architecture/system-services/process-manager.md` §2.15.2 |
| MachinePowerControl | `architecture/lifecycle/shutdown-and-reboot.md` §2.20.2 |
| InteractiveSeat / TerminalSession / SeatBindingPermit | `architecture/workspace/sessions-and-switching.md` §2.22.4–6 |
| ByteSource / ByteSink / ByteChannel | `architecture/system-services/terminal-and-io.md` §2.22.2–3 |
| UserRecord / CredentialRecord / PrincipalRef | `architecture/system-services/identity-and-credentials.md` §2.25.2–3/8 |
| SecretBufferHandle / AuthenticatedSessionHandle | `architecture/system-services/identity-and-credentials.md` §2.25.3–4 |
| WorkspaceAdmissionHandle / WorkspaceCreatePermit | `architecture/system-services/identity-and-credentials.md` §2.25.4/6 |
