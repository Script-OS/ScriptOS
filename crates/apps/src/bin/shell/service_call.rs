use apps::client;
use shared::{Error, Message, HANDLE_RIGHT_SEND};
use sos_services::console::{decimal_bytes, putdec, putstr};
use sos_services::pm_protocol::IP_PID;
use sos_services::schema::{decode_call_reply, encode_call_query, text_request, text_tag};
use sos_services::shell_protocol::PIPE_BUF_OFF;
use sos_services::syscall;

struct SendHandle(usize);

impl SendHandle {
    fn request(&self, pid: usize, msg: &Message) -> Result<Message, u32> {
        let err = syscall::handle_send(self.0, msg);
        if err != Error::Success {
            return Err(err as u32);
        }
        Ok(client::wait_reply(pid, msg.payload[0]))
    }
}

impl Drop for SendHandle {
    fn drop(&mut self) {
        let _ = syscall::handle_drop(self.0);
    }
}

fn call(service: &[u8], op: &[u8], args: &[u8]) -> Result<(u64, u64), u32> {
    let service = text_tag(service).ok_or(Error::InvalidArg as u32)?;
    let op = text_tag(op).ok_or(Error::InvalidArg as u32)?;
    let mut msg = Message::new();
    encode_call_query(&mut msg.payload, service, op);
    let (err, reg_slot) = syscall::handle_mint(IP_PID, HANDLE_RIGHT_SEND);
    if err != Error::Success {
        return Err(err as u32);
    }
    let registry = SendHandle(reg_slot);
    let binding = registry.request(IP_PID, &msg)?;
    let (pid, slot, signature) = decode_call_reply(&binding.payload)?;
    // 查询 reg 自身的操作时，内核会把同代 SEND 授权合并到现有槽。
    let provider = (slot != reg_slot).then(|| SendHandle(slot));
    text_request(&signature, args, &mut msg.payload).map_err(|err| err as u32)?;
    let reply = provider.as_ref().unwrap_or(&registry).request(pid, &msg)?;
    let status = client::vu32(&reply, 4);
    if status != 0 {
        return Err(status);
    }
    Ok((client::vu64(&reply, 8), client::vu64(&reply, 16)))
}

pub(super) fn invoke(service: &[u8], op: &[u8], args: &[u8], capture: bool) -> u32 {
    let pipe = super::SELF_BASE + PIPE_BUF_OFF;
    match call(service, op, args) {
        Ok((first, second)) => {
            let mut digits = [0; 20];
            let mut len = 0;
            for (value, separator) in [(first, b' '), (second, b'\n')] {
                let number = decimal_bytes(value as usize, &mut digits);
                for byte in number.iter().copied().chain(core::iter::once(separator)) {
                    if capture {
                        unsafe { core::ptr::write_volatile((pipe + 8 + len) as *mut u8, byte) };
                        len += 1;
                    } else {
                        syscall::putchar(byte);
                    }
                }
            }
            if capture {
                unsafe {
                    core::ptr::write_volatile(pipe as *mut u32, len as u32);
                    core::ptr::write_volatile((pipe + 4) as *mut u32, 0u32);
                }
            }
            0
        }
        Err(err) => {
            putstr("call: error ");
            putdec(err as usize);
            putstr("\n");
            err
        }
    }
}
