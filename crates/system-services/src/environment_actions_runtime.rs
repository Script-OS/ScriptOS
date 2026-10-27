//! Ordinary env/view/commit consumer of the actual transferred Session authority.
use crate::{boot_invocation as io,shell_runtime as streams,workspace_client::{self,EnvironmentClient,EnvironmentSession}};
use runtime_native::trap::{self,KernelCallError,KernelCallSuccess,TrapCall};
use shared::{environment_actions as entry,environment_service as env,kernel_abi::*};
type Execute<'a>=dyn FnMut(TrapCall)->Result<KernelCallSuccess,KernelCallError>+'a;
pub struct State { block:[u8;4096] }
impl State {pub const fn new()->Self{Self{block:[0;4096]}}}
#[derive(Debug)]
pub enum Error {Usage,Client(workspace_client::Error),Kernel(KernelCallError)}
impl From<workspace_client::Error> for Error {fn from(e:workspace_client::Error)->Self{Self::Client(e)}}
impl From<KernelCallError> for Error {fn from(e:KernelCallError)->Self{Self::Kernel(e)}}
fn end(execute:&mut Execute<'_>)->Result<AbsoluteDeadline,KernelCallError>{io::deadline(entry::initial_handles()[2],env::CALL_TICKS,&mut|c|execute(c))}
fn known(error:&Error)->bool{matches!(error,Error::Usage|Error::Client(workspace_client::Error::Input|workspace_client::Error::Environment(_)))}
fn command(state:&mut State,args:&[&str],client:&mut EnvironmentClient,session:&EnvironmentSession,
    ready:shared::namespace::ReportNodeReadyReply,control:&mut[u8;4096],execute:&mut Execute<'_>)->Result<(),Error>{
    let h=entry::initial_handles();
    if args==["env","--help"] {return streams::write(h[4],entry::USAGE,control,execute).map_err(Into::into);}
    if args!=["env"] && args!=["env","commit"] {return Err(Error::Usage);}
    let view=client.create_view(session,end(execute)?,execute)?;
    let result=(||->Result<(),Error>{
        let map=client.read_view(&view,&mut state.block,end(execute)?,execute)?;
        if args.len()==1 {
            for value in map.entries(){
                streams::write(h[4],value.key.as_bytes(),control,execute)?;
                streams::write(h[4],b"=",control,execute)?;
                streams::write(h[4],value.value.ok_or(workspace_client::Error::Protocol)?.as_bytes(),control,execute)?;
                streams::write(h[4],b"\n",control,execute)?;
            }
        }else{
            // One immutable view and original Ready receipt identify this single attempt. A
            // failed/unknown call never obtains a fresh ID and never repeats this command.
            let now=execute(TrapCall::clock_now(h[2]).map_err(KernelCallError::Kernel)?)
                .and_then(trap::BootMonotonicInstant::from_call_success)?;
            let mut id=blake3::Hasher::new();id.update(b"ScriptOS env commit command v1\0");
            id.update(&ready.child_epoch().unwrap().to_le_bytes());id.update(&ready.sequence().unwrap().to_le_bytes());
            id.update(&now.ticks().to_le_bytes());id.update(&now.clock_epoch().to_le_bytes());
            id.update(&view.view.object);id.update(&view.view.revision.to_le_bytes());
            client.commit_base(session,*id.finalize().as_bytes(),view.view.base,&map,end(execute)?,execute)?;
        }
        Ok(())
    })();
    if result.as_ref().err().is_none_or(known){view.close(execute)?;}
    result
}
/// The supplied Ordinary page is the actual MM profile2 window bound to endpoint slot7.
pub unsafe fn run(state:&mut State,args:&[&str],page:*mut u8,control:&mut[u8;4096],execute:&mut Execute<'_>)->Result<(),Error>{
    let h=entry::initial_handles();
    let buffer=workspace_client::acquire_window(h[2],h[8],1,BulkBufferProfileKey::new(2).unwrap(),page,execute)?;
    let mut client=unsafe{EnvironmentClient::new(h[0],h[2],h[7],buffer,page,RawHandle::INVALID)}?;
    let mut session=EnvironmentSession::from_reference(h[9])?;
    let ready=streams::ready_observation(control,execute)?;
    let result=command(state,args,&mut client,&session,ready,control,execute);
    if result.as_ref().err().is_none_or(known){
        session.close(execute)?;
        execute(TrapCall::close_control_buffer(buffer).map_err(KernelCallError::Kernel)?)?.expect_empty()?;
    }
    result
}
pub fn report(error:&Error,control:&mut[u8;4096],execute:&mut Execute<'_>)->Result<u32,KernelCallError>{
    let h=entry::initial_handles();
    let message=match error {
        Error::Usage=>entry::USAGE,
        Error::Client(workspace_client::Error::Environment(env::Status::Denied))=>b"env: session permission denied\r\n",
        Error::Client(workspace_client::Error::Environment(env::Status::Conflict))=>b"env: session changed; commit refused\r\n",
        Error::Client(workspace_client::Error::Environment(env::Status::Capacity))=>b"env: capacity exhausted\r\n",
        _=>b"env: operation outcome unknown\r\n",
    };
    streams::write(h[5],message,control,execute)?;Ok(if matches!(error,Error::Usage){2}else{1})
}
