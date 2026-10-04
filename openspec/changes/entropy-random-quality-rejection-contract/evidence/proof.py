"""Execute current Entropy request decoding and quality rejection in a host seam."""

import os
import pathlib
import re
import subprocess
import tempfile


ROOT = pathlib.Path(__file__).resolve().parents[4]
source = (ROOT / "crates/system-services/src/bin/entropy.rs").read_text()
request_match = re.search(
    r"(?ms)^        let request = match RandomEndpointRequest::decode\(envelope\) \{.*?^        \};",
    source,
)
quality_gate = re.search(
    r"(?ms)^        if quality != RandomQuality::Cryptographic \{.*?^        \}", source
)
if request_match is None or quality_gate is None:
    raise SystemExit("production Random request or quality branch missing")
fill = source[source.index("fn serve_random_fill(") : source.index("fn serve_random_fill(") + 7000]
assert fill.index("if quality != RandomQuality::Cryptographic") < fill.index("let caller_process")
assert fill.index("if quality != RandomQuality::Cryptographic") < fill.index("describe_buffer(buffer")
assert fill.index("if quality != RandomQuality::Cryptographic") < fill.index("volatile_zero(")
assert fill.index("if quality != RandomQuality::Cryptographic") < fill.index("core.generate(")

harness = r'''
use std::cell::RefCell;
use shared::kernel_abi::{
    AbsoluteDeadline, HandleType, KernelStatus, RawHandle, ReceivedCallerIdentity,
    ReceivedInvocationEnvelope, ReceivedIssuerKind, ReceivedSubjectKind,
    MAX_DESCRIPTOR_WORDS, MAX_HANDLE_ATTACHMENTS, MAX_INLINE_WORDS,
};
use shared::random_service::{
    RandomEndpointRequest, RandomProviderStatus, RandomQuality, RandomServiceProtocolError,
    RandomServiceReply, RANDOM_SERVICE_OPERATION_FILL,
};

#[derive(Debug)] struct RuntimeFailure;
enum EntropyFailureStage { Random }
impl RuntimeFailure { fn new(_: EntropyFailureStage, _: KernelStatus) -> Self { Self } }
#[derive(Clone)] struct Effects { status: Option<RandomProviderStatus>, output: [u8; 32], counter: u64, describes: u64 }
std::thread_local! { static EFFECTS: RefCell<Effects> = RefCell::new(Effects { status: None, output: [0xa5; 32], counter: 7, describes: 0 }); }
fn record(status: RandomProviderStatus) -> Result<(), RuntimeFailure> {
    EFFECTS.with(|state| state.borrow_mut().status = Some(status));
    Ok(())
}
fn commit_random_reply(_: RawHandle, _: RandomEndpointRequest, result: RandomServiceReply) -> Result<(), RuntimeFailure> {
    record(result.status())
}
fn commit_random_rejection(_: RawHandle, _: shared::kernel_abi::OperationId, status: RandomProviderStatus) -> Result<(), RuntimeFailure> {
    record(status)
}
fn production_quality_gate(quality: RandomQuality, reply: RawHandle, request: RandomEndpointRequest) -> Result<(), RuntimeFailure> {
__QUALITY_GATE__
    panic!("only the production mismatch branch is exercised");
}
fn production_request(envelope: ReceivedInvocationEnvelope, reply: RawHandle) -> Result<(), RuntimeFailure> {
__REQUEST_MATCH__
    match request {
        RandomEndpointRequest::RandomFill { quality, .. } => production_quality_gate(quality, reply, request),
        RandomEndpointRequest::DescribeState => panic!("unexpected operation"),
    }
}
fn envelope(quality: u64) -> ReceivedInvocationEnvelope {
    let identity = ReceivedCallerIdentity {
        process_slot: 1, process_generation: 2,
        subject_kind: ReceivedSubjectKind::User,
        issuer_kind: ReceivedIssuerKind::Assembler,
        workspace_generation: 3, subject_primary: 9, subject_role: 0,
        workspace_id: 4, package_instance_id: 5, issuer_revision: 6,
    };
    let request = RandomEndpointRequest::random_fill(
        32, RandomQuality::Cryptographic, RawHandle::new(7, 3, HandleType::Buffer).unwrap(),
    ).unwrap();
    let mut envelope = ReceivedInvocationEnvelope {
        expects_reply: true, delegated: false, interface_revision: 1,
        operation: RANDOM_SERVICE_OPERATION_FILL,
        inline_count: request.inline_count(), descriptor_word_count: request.descriptor_word_count(),
        attachment_count: request.attachment_count(), delegation_depth: 0,
        deadline: AbsoluteDeadline::new(10, 1), call_slot: 1, call_generation: 1,
        audit_trace_epoch: 1, audit_trace_sequence: 1,
        endpoint_slot: 1, endpoint_generation: 1, endpoint_epoch: 1,
        origin: identity, current_sender: identity,
        inline_words: [0; MAX_INLINE_WORDS as usize],
        descriptor_words: [0; MAX_DESCRIPTOR_WORDS as usize],
        attachments: [RawHandle::INVALID; MAX_HANDLE_ATTACHMENTS as usize],
    };
    envelope.inline_words = request.inline_words();
    envelope.inline_words[1] = quality;
    envelope.attachments[0] = request.buffer().unwrap();
    envelope
}
fn check(quality: u64, expected: RandomProviderStatus) {
    EFFECTS.with(|state| *state.borrow_mut() = Effects { status: None, output: [0xa5; 32], counter: 7, describes: 0 });
    production_request(envelope(quality), RawHandle::INVALID).unwrap();
    EFFECTS.with(|state| {
        let state = state.borrow();
        assert_eq!(state.status, Some(expected));
        assert_eq!(state.output, [0xa5; 32]);
        assert_eq!(state.counter, 7);
        assert_eq!(state.describes, 0);
    });
    println!("quality={quality}: status={expected:?}, counter/output/describe unchanged");
}
fn main() {
    assert!(matches!(RandomEndpointRequest::decode(envelope(2)), Ok(RandomEndpointRequest::RandomFill { quality: RandomQuality::DeterministicTest, .. })));
    check(2, RandomProviderStatus::NotAuthorized);
    for quality in [0, 3, 0x101] {
        assert_eq!(RandomEndpointRequest::decode(envelope(quality)), Err(RandomServiceProtocolError::InvalidShape));
        check(quality, RandomProviderStatus::InvalidRequest);
    }
}
'''.replace("__QUALITY_GATE__", quality_gate.group()).replace("__REQUEST_MATCH__", request_match.group())

with tempfile.TemporaryDirectory(prefix="scriptos-random-quality-") as directory:
    project = pathlib.Path(directory)
    (project / "src").mkdir()
    (project / "Cargo.toml").write_text(
        '[package]\nname="random-quality-proof"\nversion="0.1.0"\nedition="2021"\n'
        f'[dependencies]\nshared={{path="{ROOT / "crates/shared"}"}}\n[workspace]\n'
    )
    (project / "src/main.rs").write_text(harness)
    environment = os.environ.copy()
    environment["RUSTC"] = subprocess.check_output(
        ["rustup", "which", "rustc", "--toolchain", "stable"], text=True
    ).strip()
    environment["CARGO_TARGET_DIR"] = str(project / "target")
    subprocess.run(
        ["rustup", "run", "stable", "cargo", "run", "--offline", "--quiet", "--manifest-path", str(project / "Cargo.toml")],
        env=environment,
        check=True,
    )
