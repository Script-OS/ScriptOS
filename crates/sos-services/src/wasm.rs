//! wasm MVP 解释器子集（Task I，D46）——service-exec 的执行核心。
//!
//! 支持子集（D46 授权面）：二进制模块解析（magic/version/type/import/
//! function/memory/global/export/code/data 段，最小校验 + 结构化错误）+ i32/i64
//! 栈机（算术/比较/clz/ctz/popcnt/移位/旋转）+ i32/i64 线性内存 load/store
//! + 控制流（block/loop/br/br_if/br_table/call）+ **import 调用**（经宿主闭包桥接
//! 真实 syscall = libos 雏形，见 service_exec.rs 的 import_call 闭包）。
//!
//! 明确不支持（MVP 子集外，Deferred Concerns 已登记）：if/else/
//! call_indirect、f32/f64、table 段语义、memory.grow、多内存、
//! start 段执行、非 func import。**无类型验证器**（模块受信任/已知；
//! 验证器与完整特性属 Deferred 升级路径）。任何结构/执行错误返回
//! [`Error`]，由 service-exec 打印诊断并走 pm 退出协议（不静默）。
//!
//! 实现形态约束（D46）：零依赖、no_std、无堆分配——解析结果与执行状态全部
//! 落在调用方提供的栈/缓冲上（service-exec 把值栈与线性内存放在 MM 可写
//! 区块，本模块只经切片访问）。单 hart 顺序执行，无并发路径。

/// 表容量上限（覆盖双轨 `sos-app` 与标准 WASI Preview 1 模块；超限 = TooComplex 结构化拒绝）。
pub const MAX_TYPES: usize = 24;
const MAX_PARAMS: usize = 12;
pub const MAX_IMPORTS: usize = 20;
pub const MAX_FUNCS: usize = 48;
pub const MAX_EXPORTS: usize = 16;
pub const MAX_DATA: usize = 8;
const MAX_GLOBALS: usize = 8;
pub const MAX_LOCALS: usize = 32;
/// 调用深度上限（覆盖 Rust async Future 状态机多层轮询栈）。
const FRAME_DEPTH: usize = 24;
/// 控制栈深度上限（覆盖 LLVM Stackifier 生成的跨函数嵌套 block/loop/if/br_table 标签）。
const CTRL_DEPTH: usize = 96;

/// 解释器结构化错误（模块解析失败/非法指令/栈溢出 → 诊断 + 进程退出协议）。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Error {
    /// magic 错误（读到的 u32；期望 0x0061736D）。
    BadMagic(u32),
    /// 版本错误（期望 1）。
    BadVersion(u32),
    /// 段结构非法（越界 / LEB 非法 / 名字超限 / 数据 offset expr 非 const）。
    Malformed,
    /// 超出固定表容量（MAX_* 上限，POC 子集边界）。
    TooComplex,
    /// 合法 wasm 但超出 MVP 子集（if/else/call_indirect 等）。
    UnsupportedOpcode(u8, usize),
    /// import 类型非 func（table/memory/global import 不支持）。
    UnsupportedImport(u8),
    /// 宿主未提供这个名字和签名的函数。
    UnboundImport(usize),
    /// 未知 opcode 字节。
    UnknownOpcode(u8, usize),
    /// 值栈下溢。
    StackUnderflow,
    /// 值栈上溢（超调用方提供的槽数）。
    StackOverflow,
    /// 调用深度超限。
    CallDepth,
    /// call 函数索引非法。
    BadCall(usize),
    /// br 标签深度非法。
    BadLabel(usize),
    /// local 索引越界。
    BadLocal(usize),
    /// global 索引越界或向不可变 global 赋值。
    BadGlobal(usize),
    /// 线性内存越界（有效地址）。
    MemOob(usize),
    /// 陷阱（unreachable / 除零）。
    Trap,
    /// 无 func 导出入口。
    NoEntryPoint,
}

impl Error {
    /// 诊断描述（执行器日志用；结构化错误不静默）。返回（名字, 参数0, 参数1）。
    pub fn describe(&self) -> (&'static str, usize, usize) {
        match *self {
            Error::BadMagic(v) => ("BadMagic", v as usize, 0),
            Error::BadVersion(v) => ("BadVersion", v as usize, 0),
            Error::Malformed => ("Malformed", 0, 0),
            Error::TooComplex => ("TooComplex", 0, 0),
            Error::UnsupportedOpcode(op, pc) => ("UnsupportedOpcode", op as usize, pc),
            Error::UnsupportedImport(k) => ("UnsupportedImport", k as usize, 0),
            Error::UnboundImport(i) => ("UnboundImport", i, 0),
            Error::UnknownOpcode(op, pc) => ("UnknownOpcode", op as usize, pc),
            Error::StackUnderflow => ("StackUnderflow", 0, 0),
            Error::StackOverflow => ("StackOverflow", 0, 0),
            Error::CallDepth => ("CallDepth", 0, 0),
            Error::BadCall(i) => ("BadCall", i, 0),
            Error::BadLabel(d) => ("BadLabel", d, 0),
            Error::BadLocal(i) => ("BadLocal", i, 0),
            Error::BadGlobal(i) => ("BadGlobal", i, 0),
            Error::MemOob(a) => ("MemOob", a, 0),
            Error::Trap => ("Trap", 0, 0),
            Error::NoEntryPoint => ("NoEntryPoint", 0, 0),
        }
    }
}

/// 函数类型（参数/结果类型字节：0x7F=i32、0x7E=i64）。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct FuncType {
    pub params: [u8; MAX_PARAMS],
    pub n_params: usize,
    pub results: [u8; 2],
    pub n_results: usize,
}

/// import 条目（MVP 仅 func import；24 字节名槽可容纳 `wasi_snapshot_preview1` 与 `fd_prestat_dir_name`）。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Import {
    pub module: [u8; 24],
    pub module_len: usize,
    pub field: [u8; 24],
    pub field_len: usize,
    pub kind: u8,
    pub type_idx: usize,
}

/// 导出条目。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Export {
    pub name: [u8; 24],
    pub name_len: usize,
    pub kind: u8,
    pub idx: usize,
}

/// 定义函数的代码体（locals 类型表 + 指令区间，指令在模块缓冲内）。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct CodeBody {
    pub locals: [u8; MAX_LOCALS],
    pub n_locals: usize,
    pub body_off: usize,
    pub body_len: usize,
}

/// 数据段（地址 = offset expr 的 i32.const 结果；字节仍在模块缓冲内）。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct DataSeg {
    pub addr: u32,
    pub off: usize,
    pub len: usize,
}

#[derive(Debug, PartialEq, Clone, Copy, Default)]
struct Global {
    initial: u64,
    mutable: bool,
}

/// 解析产物（全部固定数组，落在调用方栈上）。
#[derive(Debug, PartialEq)]
pub struct Module {
    pub types: [FuncType; MAX_TYPES],
    pub n_types: usize,
    pub imports: [Import; MAX_IMPORTS],
    pub n_imports: usize,
    /// 全部函数（import 在前、定义在后）的 type idx。
    pub func_types: [usize; MAX_FUNCS],
    pub n_funcs: usize,
    pub code: [CodeBody; MAX_FUNCS],
    pub n_code: usize,
    pub exports: [Export; MAX_EXPORTS],
    pub n_exports: usize,
    pub mem_pages_min: u32,
    globals: [Global; MAX_GLOBALS],
    n_globals: usize,
    pub data: [DataSeg; MAX_DATA],
    pub n_data: usize,
}

impl Module {
    pub const fn new() -> Self {
        Module {
            types: [FuncType {
                params: [0; MAX_PARAMS],
                n_params: 0,
                results: [0; 2],
                n_results: 0,
            }; MAX_TYPES],
            n_types: 0,
            imports: [Import {
                module: [0; 24],
                module_len: 0,
                field: [0; 24],
                field_len: 0,
                kind: 0,
                type_idx: 0,
            }; MAX_IMPORTS],
            n_imports: 0,
            func_types: [0; MAX_FUNCS],
            n_funcs: 0,
            code: [CodeBody {
                locals: [0; MAX_LOCALS],
                n_locals: 0,
                body_off: 0,
                body_len: 0,
            }; MAX_FUNCS],
            n_code: 0,
            exports: [Export {
                name: [0; 24],
                name_len: 0,
                kind: 0,
                idx: 0,
            }; MAX_EXPORTS],
            n_exports: 0,
            mem_pages_min: 0,
            globals: [Global {
                initial: 0,
                mutable: false,
            }; MAX_GLOBALS],
            n_globals: 0,
            data: [DataSeg {
                addr: 0,
                off: 0,
                len: 0,
            }; MAX_DATA],
            n_data: 0,
        }
    }

    pub fn reset(&mut self) {
        self.n_types = 0;
        self.n_imports = 0;
        self.n_funcs = 0;
        self.n_code = 0;
        self.n_exports = 0;
        self.mem_pages_min = 0;
        self.n_globals = 0;
        self.n_data = 0;
    }
}

impl Default for Module {
    fn default() -> Self {
        Self::new()
    }
}

// ---------------------------------------------------------------------------
// 底层读取 helper（LEB128 有界解码；越界 = Malformed）
// ---------------------------------------------------------------------------

fn rd_u8(buf: &[u8], pos: &mut usize) -> Result<u8, Error> {
    let b = *buf.get(*pos).ok_or(Error::Malformed)?;
    *pos += 1;
    Ok(b)
}

fn rd_u32(buf: &[u8], pos: &mut usize) -> Result<u32, Error> {
    let mut v: u32 = 0;
    let mut shift = 0u32;
    loop {
        let b = rd_u8(buf, pos)?;
        v |= ((b & 0x7F) as u32) << shift;
        if b & 0x80 == 0 {
            return Ok(v);
        }
        shift += 7;
        if shift >= 35 {
            return Err(Error::Malformed);
        }
    }
}

fn rd_i32(buf: &[u8], pos: &mut usize) -> Result<i32, Error> {
    let mut v: u32 = 0;
    let mut shift = 0u32;
    let mut b: u8;
    loop {
        b = rd_u8(buf, pos)?;
        v |= ((b & 0x7F) as u32) << shift;
        if b & 0x80 == 0 {
            break;
        }
        shift += 7;
        if shift >= 35 {
            return Err(Error::Malformed);
        }
    }
    let decoded_bits = shift + 7;
    if decoded_bits < 32 && (b & 0x40) != 0 {
        v |= !0u32 << decoded_bits;
    }
    Ok(v as i32)
}

fn rd_i64(buf: &[u8], pos: &mut usize) -> Result<i64, Error> {
    let mut v: u64 = 0;
    let mut shift = 0u64;
    let mut b: u8;
    loop {
        b = rd_u8(buf, pos)?;
        v |= ((b & 0x7F) as u64) << shift;
        if b & 0x80 == 0 {
            break;
        }
        shift += 7;
        if shift >= 70 {
            return Err(Error::Malformed);
        }
    }
    let decoded_bits = shift + 7;
    if decoded_bits < 64 && (b & 0x40) != 0 {
        v |= !0u64 << decoded_bits;
    }
    Ok(v as i64)
}

/// 段级 Reader（受 end 约束；内部经子切片调用 rd_* 保证不越段读取）。
struct Reader<'a> {
    buf: &'a [u8],
    pos: usize,
    end: usize,
}

impl<'a> Reader<'a> {
    fn u8(&mut self) -> Result<u8, Error> {
        if self.pos >= self.end {
            return Err(Error::Malformed);
        }
        let b = self.buf[self.pos];
        self.pos += 1;
        Ok(b)
    }
    fn u32_leb(&mut self) -> Result<u32, Error> {
        let bounded = &self.buf[..self.end];
        let v = rd_u32(bounded, &mut self.pos)?;
        Ok(v)
    }
    fn i32_leb(&mut self) -> Result<i32, Error> {
        let bounded = &self.buf[..self.end];
        let v = rd_i32(bounded, &mut self.pos)?;
        Ok(v)
    }
    fn name(&mut self, out: &mut [u8]) -> Result<usize, Error> {
        let len = self.u32_leb()? as usize;
        if len > out.len() || self.pos + len > self.end {
            return Err(Error::Malformed);
        }
        out[..len].copy_from_slice(&self.buf[self.pos..self.pos + len]);
        self.pos += len;
        Ok(len)
    }
    fn skip(&mut self, n: usize) -> Result<(), Error> {
        if self.pos + n > self.end {
            return Err(Error::Malformed);
        }
        self.pos += n;
        Ok(())
    }
}

// ---------------------------------------------------------------------------
// 模块解析（最小校验 + 结构化错误；段 id 未知/custom 的处理见 parse）
// ---------------------------------------------------------------------------

pub fn parse(buf: &[u8]) -> Result<Module, Error> {
    let mut m = Module::new();
    parse_into(buf, &mut m)?;
    Ok(m)
}

/// 原地解析到调用方提供的 `Module` 缓冲（避免占用 `service-exec` 的 16 KiB 栈）。
pub fn parse_into(buf: &[u8], m: &mut Module) -> Result<(), Error> {
    m.reset();
    if buf.len() < 8 {
        return Err(Error::Malformed);
    }
    let magic = u32::from_le_bytes([buf[0], buf[1], buf[2], buf[3]]);
    if magic != 0x6D73_6100 {
        return Err(Error::BadMagic(magic));
    }
    let ver = u32::from_le_bytes([buf[4], buf[5], buf[6], buf[7]]);
    if ver != 1 {
        return Err(Error::BadVersion(ver));
    }
    let mut pos = 8usize;
    while pos < buf.len() {
        // 顶层 reader（段头在 buf 上直接读）
        if buf[pos] == 0 {
            // custom 段（标准允许；MVP 跳过）
            let mut r = Reader {
                buf,
                pos: pos + 1,
                end: buf.len(),
            };
            let size = r.u32_leb()? as usize;
            r.skip(size)?;
            pos = r.pos;
            continue;
        }
        let mut head = Reader {
            buf,
            pos,
            end: buf.len(),
        };
        let id = head.u8()?;
        let size = head.u32_leb()? as usize;
        let sec_end = head
            .pos
            .checked_add(size)
            .filter(|e| *e <= buf.len())
            .ok_or(Error::Malformed)?;
        let mut sec = Reader {
            buf,
            pos: head.pos,
            end: sec_end,
        };
        match id {
            1 => {
                parse_types(m, &mut sec)?;
                require_end(&sec)?;
            }
            2 => {
                parse_imports(m, &mut sec)?;
                require_end(&sec)?;
            }
            3 => {
                parse_functions(m, &mut sec)?;
                require_end(&sec)?;
            }
            4 | 8 | 9 => {
                // table/start/element：MVP 子集不支持，整段跳过
                // （子集边界 = 支持面内模块不使用；出现即视为「可解析但不
                // 执行」——start 段不执行，与 D46 子集声明一致）。
            }
            5 => {
                parse_memory(m, &mut sec)?;
                require_end(&sec)?;
            }
            6 => {
                parse_globals(m, &mut sec)?;
                require_end(&sec)?;
            }
            7 => {
                parse_exports(m, &mut sec)?;
                require_end(&sec)?;
            }
            10 => {
                parse_code(m, &mut sec)?;
                require_end(&sec)?;
            }
            11 => {
                parse_data(m, &mut sec)?;
                require_end(&sec)?;
            }
            _ => return Err(Error::Malformed),
        }
        pos = sec_end;
    }
    // 交叉校验：function 段数量 == code 段数量；type idx 全部合法
    if m.n_funcs != m.n_imports + m.n_code {
        return Err(Error::Malformed);
    }
    for i in 0..m.n_funcs {
        if m.func_types[i] >= m.n_types {
            return Err(Error::Malformed);
        }
    }
    Ok(())
}

/// 段解析必须完整消费（残留字节 = 结构非法）。
fn require_end(r: &Reader) -> Result<(), Error> {
    if r.pos != r.end {
        return Err(Error::Malformed);
    }
    Ok(())
}

fn parse_types(m: &mut Module, r: &mut Reader) -> Result<(), Error> {
    let count = r.u32_leb()? as usize;
    if count > MAX_TYPES || m.n_types + count > MAX_TYPES {
        return Err(Error::TooComplex);
    }
    for _ in 0..count {
        if r.u8()? != 0x60 {
            return Err(Error::Malformed);
        }
        let np = r.u32_leb()? as usize;
        if np > MAX_PARAMS {
            return Err(Error::TooComplex);
        }
        let mut ft = FuncType {
            params: [0; MAX_PARAMS],
            n_params: np,
            results: [0; 2],
            n_results: 0,
        };
        for i in 0..np {
            let t = r.u8()?;
            if t != 0x7F && t != 0x7E {
                return Err(Error::Malformed);
            }
            ft.params[i] = t;
        }
        let nr = r.u32_leb()? as usize;
        if nr > 2 {
            return Err(Error::TooComplex);
        }
        for i in 0..nr {
            let t = r.u8()?;
            if t != 0x7F && t != 0x7E {
                return Err(Error::Malformed);
            }
            ft.results[i] = t;
        }
        ft.n_results = nr;
        m.types[m.n_types] = ft;
        m.n_types += 1;
    }
    Ok(())
}

fn parse_imports(m: &mut Module, r: &mut Reader) -> Result<(), Error> {
    let count = r.u32_leb()? as usize;
    if count > MAX_IMPORTS || m.n_imports + count > MAX_IMPORTS || m.n_funcs + count > MAX_FUNCS {
        return Err(Error::TooComplex);
    }
    for _ in 0..count {
        let mut imp = Import {
            module: [0; 24],
            module_len: 0,
            field: [0; 24],
            field_len: 0,
            kind: 0,
            type_idx: 0,
        };
        imp.module_len = r.name(&mut imp.module)?;
        imp.field_len = r.name(&mut imp.field)?;
        imp.kind = r.u8()?;
        match imp.kind {
            0 => {
                imp.type_idx = r.u32_leb()? as usize;
                m.func_types[m.n_funcs] = imp.type_idx;
                m.n_funcs += 1;
            }
            other => return Err(Error::UnsupportedImport(other)),
        }
        m.imports[m.n_imports] = imp;
        m.n_imports += 1;
    }
    Ok(())
}

fn parse_functions(m: &mut Module, r: &mut Reader) -> Result<(), Error> {
    let count = r.u32_leb()? as usize;
    if m.n_funcs + count > MAX_FUNCS {
        return Err(Error::TooComplex);
    }
    for _ in 0..count {
        let t = r.u32_leb()? as usize;
        m.func_types[m.n_funcs] = t;
        m.n_funcs += 1;
    }
    Ok(())
}

fn parse_memory(m: &mut Module, r: &mut Reader) -> Result<(), Error> {
    let count = r.u32_leb()? as usize;
    if count > 1 {
        return Err(Error::TooComplex);
    }
    if count == 1 {
        let flags = r.u8()?;
        if flags & !1 != 0 {
            return Err(Error::Malformed);
        }
        m.mem_pages_min = r.u32_leb()?;
        if flags & 1 != 0 {
            let _max = r.u32_leb()?;
        }
    }
    Ok(())
}

fn parse_globals(m: &mut Module, r: &mut Reader) -> Result<(), Error> {
    let count = r.u32_leb()? as usize;
    if count > MAX_GLOBALS - m.n_globals {
        return Err(Error::TooComplex);
    }
    for _ in 0..count {
        let ty = r.u8()?;
        let mutable = match r.u8()? {
            0 => false,
            1 => true,
            _ => return Err(Error::Malformed),
        };
        let initial = match (ty, r.u8()?) {
            (0x7f, 0x41) => sext32(r.i32_leb()? as u32),
            (0x7e, 0x42) => rd_i64(&r.buf[..r.end], &mut r.pos)? as u64,
            _ => return Err(Error::Malformed),
        };
        if r.u8()? != 0x0b {
            return Err(Error::Malformed);
        }
        m.globals[m.n_globals] = Global { initial, mutable };
        m.n_globals += 1;
    }
    Ok(())
}

fn parse_exports(m: &mut Module, r: &mut Reader) -> Result<(), Error> {
    let count = r.u32_leb()? as usize;
    if m.n_exports + count > MAX_EXPORTS {
        return Err(Error::TooComplex);
    }
    for _ in 0..count {
        let mut e = Export {
            name: [0; 24],
            name_len: 0,
            kind: 0,
            idx: 0,
        };
        e.name_len = r.name(&mut e.name)?;
        e.kind = r.u8()?;
        e.idx = r.u32_leb()? as usize;
        m.exports[m.n_exports] = e;
        m.n_exports += 1;
    }
    Ok(())
}

fn parse_code(m: &mut Module, r: &mut Reader) -> Result<(), Error> {
    let count = r.u32_leb()? as usize;
    if m.n_code + count > MAX_FUNCS {
        return Err(Error::TooComplex);
    }
    for _ in 0..count {
        let body_size = r.u32_leb()? as usize;
        let body_end = r
            .pos
            .checked_add(body_size)
            .filter(|e| *e <= r.end)
            .ok_or(Error::Malformed)?;
        let mut body = Reader {
            buf: r.buf,
            pos: r.pos,
            end: body_end,
        };
        let mut locals = [0u8; MAX_LOCALS];
        let mut n_locals = 0usize;
        let groups = body.u32_leb()? as usize;
        for _ in 0..groups {
            let n = body.u32_leb()? as usize;
            let t = body.u8()?;
            if t != 0x7F && t != 0x7E {
                return Err(Error::Malformed);
            }
            for _ in 0..n {
                if n_locals >= MAX_LOCALS {
                    return Err(Error::TooComplex);
                }
                locals[n_locals] = t;
                n_locals += 1;
            }
        }
        m.code[m.n_code] = CodeBody {
            locals,
            n_locals,
            body_off: body.pos,
            body_len: body_end - body.pos,
        };
        m.n_code += 1;
        r.pos = body_end;
    }
    Ok(())
}

fn parse_data(m: &mut Module, r: &mut Reader) -> Result<(), Error> {
    let count = r.u32_leb()? as usize;
    if count > MAX_DATA || m.n_data + count > MAX_DATA {
        return Err(Error::TooComplex);
    }
    for _ in 0..count {
        if r.u32_leb()? != 0 {
            return Err(Error::TooComplex); // 多内存
        }
        // offset expr：MVP 仅支持 i32.const + end
        if r.u8()? != 0x41 {
            return Err(Error::Malformed);
        }
        let addr = r.i32_leb()? as u32;
        if r.u8()? != 0x0B {
            return Err(Error::Malformed);
        }
        let len = r.u32_leb()? as usize;
        let off = r.pos;
        r.skip(len)?;
        m.data[m.n_data] = DataSeg { addr, off, len };
        m.n_data += 1;
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// 执行引擎（栈机）
// ---------------------------------------------------------------------------

const KIND_BLOCK: u8 = 0;
const KIND_LOOP: u8 = 1;
const KIND_FUNC: u8 = 2;

#[derive(Clone, Copy)]
struct Frame {
    func: usize,
    /// 返回点（调用方 pc；仅调用路径有效）。
    pc: usize,
    /// 本帧值栈基址（调用方参数弹出后的 sp）。
    base_sp: usize,
    /// 本帧函数标签在控制栈中的位置；return 和 br 只在当前函数内寻址。
    func_label: usize,
    n_locals: usize,
    locals: [u64; MAX_LOCALS],
}

#[derive(Clone, Copy)]
struct Ctrl {
    kind: u8,
    /// 标签入口处的值栈高度（br 截断用）。
    height: usize,
    /// loop 的起始指令偏移（br 跳回目标）。
    start: usize,
    /// 块返回值个数（0 = void 0x40，1 = i32/i64 块结果）。
    arity: u8,
}

/// 值栈 push（i32 以符号扩展后的 u64 存储；i64 原样）。
fn push(vs: &mut [u64], sp: &mut usize, v: u64) -> Result<(), Error> {
    if *sp >= vs.len() {
        return Err(Error::StackOverflow);
    }
    vs[*sp] = v;
    *sp += 1;
    Ok(())
}

fn pop(vs: &mut [u64], sp: &mut usize) -> Result<u64, Error> {
    if *sp == 0 {
        return Err(Error::StackUnderflow);
    }
    *sp -= 1;
    Ok(vs[*sp])
}

/// i32 值符号扩展（解释器内 i32 一律以 sext32 形式存栈）。
fn sext32(v: u32) -> u64 {
    (v as i32 as i64) as u64
}

/// 完整消费 br_table 的标签向量及默认标签，返回无符号索引选中的深度。
fn branch_table(buf: &[u8], pos: &mut usize, index: u32) -> Result<u32, Error> {
    let count = rd_u32(buf, pos)?;
    let mut choice = None;
    for i in 0..count {
        let depth = rd_u32(buf, pos)?;
        if i == index {
            choice = Some(depth);
        }
    }
    let default = rd_u32(buf, pos)?;
    Ok(choice.unwrap_or(default))
}

/// 指令 + 操作数总长（pc 推进与 br 标签扫描共用）。
fn op_len(buf: &[u8], pc: usize) -> Result<usize, Error> {
    let op = *buf.get(pc).ok_or(Error::Malformed)?;
    let mut o = pc + 1;
    match op {
        0x02 | 0x03 | 0x04 => {
            rd_u8(buf, &mut o)?;
        }
        0x0C | 0x0D | 0x10 | 0x20..=0x24 => {
            rd_u32(buf, &mut o)?;
        }
        0x0E => {
            branch_table(buf, &mut o, u32::MAX)?;
        }
        0x11 => {
            rd_u32(buf, &mut o)?;
            rd_u32(buf, &mut o)?;
        }
        0x28..=0x3E => {
            rd_u32(buf, &mut o)?; // align（忽略）
            rd_u32(buf, &mut o)?; // offset
        }
        0x3F | 0x40 => {
            rd_u8(buf, &mut o)?; // memidx
        }
        0x41 => {
            rd_i32(buf, &mut o)?;
        }
        0x42 => {
            rd_i64(buf, &mut o)?;
        }
        _ => {}
    }
    Ok(o - pc)
}

/// 从当前 pc 向前找匹配的 end（块标签的跳转目标；深度计数跳过嵌套结构）。
/// `initial_depth` = 目标块之上仍打开的结构数 + 1（目标块自身）——br 的标签
/// 深度即目标块之上打开的结构数，故调用方传 depth + 1。
fn matching_end(buf: &[u8], mut pc: usize, initial_depth: u32) -> Result<usize, Error> {
    let mut depth = initial_depth;
    loop {
        let op = *buf.get(pc).ok_or(Error::Malformed)?;
        match op {
            0x02 | 0x03 | 0x04 => depth += 1,
            0x0B => {
                depth -= 1;
                if depth == 0 {
                    return Ok(pc);
                }
            }
            _ => {}
        }
        pc += op_len(buf, pc)?;
    }
}

/// 从 `if` 主体起点向前查找同层 `else`（返回 `else` 后首条指令偏移）或 `end`（返回 `end` 偏移）。
fn matching_else_or_end(buf: &[u8], mut pc: usize) -> Result<usize, Error> {
    let mut depth = 1u32;
    loop {
        let op = *buf.get(pc).ok_or(Error::Malformed)?;
        match op {
            0x02 | 0x03 | 0x04 => depth += 1,
            0x05 if depth == 1 => return Ok(pc + 1),
            0x0B => {
                depth -= 1;
                if depth == 0 {
                    return Ok(pc);
                }
            }
            _ => {}
        }
        pc += op_len(buf, pc)?;
    }
}

/// 函数返回公共路径（自然 end 与 br 到函数标签共用）：取出返回值（≤1）→
/// 截断值栈到被返回帧的 base_sp → 弹帧 → 返回调用方 pc。返回 None = 入口
/// 函数返回（程序完成）。
fn ret_from_func(
    module: &Module,
    vs: &mut [u64],
    sp: &mut usize,
    frames: &mut [Frame; FRAME_DEPTH],
    nf: &mut usize,
) -> Result<Option<usize>, Error> {
    let callee = frames[*nf - 1];
    let ft = &module.types[module.func_types[callee.func]];
    let result = if ft.n_results == 1 {
        if *sp <= callee.base_sp {
            return Err(Error::StackUnderflow);
        }
        Some(vs[*sp - 1])
    } else {
        None
    };
    let base = callee.base_sp;
    *nf -= 1;
    *sp = base;
    if let Some(v) = result {
        push(vs, sp, v)?;
    }
    if *nf == 0 {
        Ok(None)
    } else {
        Ok(Some(frames[*nf - 1].pc))
    }
}

/// br 标签跳转（br/br_if/return 共用）：loop → 跳回 start；block → 跳到
/// 匹配的 end（end 指令随后执行并弹标签）；函数级 → [`ret_from_func`]。
/// 返回 None = 入口函数返回（程序完成）；Some(pc) = 跳转目标。
fn do_br(
    module: &Module,
    buf: &[u8],
    depth: usize,
    pc: usize,
    sp: &mut usize,
    ctrls: &mut [Ctrl; CTRL_DEPTH],
    nc: &mut usize,
    frames: &mut [Frame; FRAME_DEPTH],
    nf: &mut usize,
    vs: &mut [u64],
) -> Result<Option<usize>, Error> {
    if depth >= *nc - frames[*nf - 1].func_label {
        return Err(Error::BadLabel(depth));
    }
    let target = ctrls[*nc - 1 - depth];
    match target.kind {
        KIND_LOOP => {
            *nc -= depth;
            *sp = target.height;
            Ok(Some(target.start))
        }
        KIND_BLOCK => {
            // 弹出目标块之上的全部标签（br 语义 = 退出所有内层结构），
            // 若块带单个返回值则保留栈顶值，随后跳转到块的 end（end 弹掉目标块自身）。
            let val = if target.arity == 1 {
                Some(pop(vs, sp)?)
            } else {
                None
            };
            *nc -= depth;
            *sp = target.height;
            if let Some(v) = val {
                push(vs, sp, v)?;
            }
            Ok(Some(matching_end(buf, pc, depth as u32 + 1)?))
        }
        _ => {
            *nc = *nc - 1 - depth;
            ret_from_func(module, vs, sp, frames, nf)
        }
    }
}

/// 数据段实例化（线性内存写入；显式 memory 段为子集边界）。
fn instantiate_data(module: &Module, buf: &[u8], mem: &mut [u8]) -> Result<(), Error> {
    if module.n_data > 0 && module.mem_pages_min == 0 {
        return Err(Error::Malformed);
    }
    for i in 0..module.n_data {
        let d = &module.data[i];
        let start = d.addr as usize;
        let end = start.checked_add(d.len).ok_or(Error::MemOob(start))?;
        let src_end = d.off.checked_add(d.len).ok_or(Error::Malformed)?;
        let src = buf.get(d.off..src_end).ok_or(Error::Malformed)?;
        let dst = mem.get_mut(start..end).ok_or(Error::MemOob(start))?;
        dst.copy_from_slice(src);
    }
    Ok(())
}

/// 应用实例可调用的宿主操作。`vfs` 接收操作码、路径快照和来宾数据缓冲。
pub struct AppHost<'a> {
    pub vfs: &'a mut dyn FnMut(u8, &[u8], &mut [u8]) -> Result<usize, u32>,
    pub print: &'a mut dyn FnMut(u8),
    pub monotonic_ticks: &'a mut dyn FnMut() -> u64,
    pub yield_now: &'a mut dyn FnMut(),
    pub ws_send: &'a mut dyn FnMut(u8, &[u8]) -> Result<(), shared::Error>,
    /// 成功时仅填充返回长度的前缀（1..=WS_FRAME_MAX），错误时保持缓冲区原值。
    pub ws_recv: &'a mut dyn FnMut(&mut [u8; shared::WS_FRAME_MAX]) -> Result<(u8, usize), shared::Error>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Execution {
    pub instructions: u64,
    pub status: u32,
}

/// 载入失败在第一条来宾指令之前发生，执行故障可带有已经输出的字节。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RunError {
    Load(Error),
    Execution(Error),
}

enum ImportAction {
    Continue(Option<u64>),
    Exit(u32),
}

/// 执行 ScriptOS 应用（`env.*` 或 `wasi_snapshot_preview1.*`），使用默认栈上 WASI 暂存区。
/// 在栈受限环境（如 `service-exec`）请使用 [`run_app_with_wasi`] 传入外部暂存区与有状态 FD 后端。
pub fn run_app(
    module: &Module,
    buf: &[u8],
    vs: &mut [u64],
    mem: &mut [u8],
    startup: &[u8; shared::startup::SIZE],
    input: &[u8],
    host: AppHost<'_>,
) -> Result<Execution, RunError> {
    let mut wasi_scratch = crate::wasm_wasi::WasiScratch::new();
    let mut no_fds = crate::wasm_wasi::NoWasiFds;
    run_app_with_wasi(
        module,
        buf,
        vs,
        mem,
        startup,
        input,
        &mut wasi_scratch,
        &mut no_fds,
        host,
    )
}

/// 执行 ScriptOS 应用，同时支持原生 `env.*` 双轨 ABI 与可选 `wasi_snapshot_preview1.*` 适配器。
/// 所有 import 签名在第一条来宾指令执行前校验绑定。
#[allow(clippy::too_many_arguments)]
pub fn run_app_with_wasi(
    module: &Module,
    buf: &[u8],
    vs: &mut [u64],
    mem: &mut [u8],
    startup: &[u8; shared::startup::SIZE],
    mut input: &[u8],
    wasi_scratch: &mut crate::wasm_wasi::WasiScratch,
    wasi_fds: &mut dyn crate::wasm_wasi::WasiFdOps,
    mut host: AppHost<'_>,
) -> Result<Execution, RunError> {
    #[derive(Clone, Copy)]
    enum HostFn {
        Print,
        Startup,
        Read,
        Vfs,
        MonotonicTicks,
        YieldNow,
        WsSend,
        WsRecv,
        Wasi(crate::wasm_wasi::WasiFn),
    }

    let mut imports = [HostFn::Print; MAX_IMPORTS];
    let mut uses_wasi = false;
    for (i, import) in module.imports[..module.n_imports].iter().enumerate() {
        let ty = &module.types[import.type_idx];
        let mod_name = &import.module[..import.module_len];
        let field = &import.field[..import.field_len];
        let params = &ty.params[..ty.n_params];
        let results = &ty.results[..ty.n_results];
        imports[i] = if mod_name == b"env" {
            match (field, params, results) {
                (b"print", [0x7f], []) => HostFn::Print,
                (b"startup", [0x7f], []) => HostFn::Startup,
                (b"read", [0x7f, 0x7f], [0x7f]) => HostFn::Read,
                (b"vfs", [0x7f, 0x7f, 0x7f, 0x7f, 0x7f], [0x7f]) => HostFn::Vfs,
                (b"monotonic_ticks", [], [0x7e]) => HostFn::MonotonicTicks,
                (b"yield_now", [], []) => HostFn::YieldNow,
                (b"ws_send", [0x7f, 0x7f, 0x7f], [0x7f]) => HostFn::WsSend,
                (b"ws_recv", [0x7f], [0x7f]) => HostFn::WsRecv,
                _ => return Err(RunError::Load(Error::UnboundImport(i))),
            }
        } else if mod_name == b"wasi_snapshot_preview1" {
            uses_wasi = true;
            match crate::wasm_wasi::bind_import(field, params, results) {
                Some(wfn) => HostFn::Wasi(wfn),
                None => return Err(RunError::Load(Error::UnboundImport(i))),
            }
        } else {
            return Err(RunError::Load(Error::UnboundImport(i)));
        };
    }
    if uses_wasi {
        wasi_scratch.reset();
    }
    let (entry, mem) = instantiate(module, buf, mem).map_err(RunError::Load)?;
    let exec_res = execute_inner(module, buf, vs, mem, entry, |i, args, memory| {
        match imports[i] {
            HostFn::Print => (host.print)(args[0] as u8),
            HostFn::MonotonicTicks => return Ok(ImportAction::Continue(Some((host.monotonic_ticks)()))),
            HostFn::YieldNow => (host.yield_now)(),
            HostFn::WsSend => {
                let len = args[2] as u32 as usize;
                let result = match (u8::try_from(args[0] as u32), len) {
                    (Ok(dst), 1..=shared::WS_FRAME_MAX) => {
                        let frame = guest_buffer(memory, args[1], len)?;
                        (host.ws_send)(dst, frame).map(|()| 0)
                    }
                    _ => Err(shared::Error::InvalidArg),
                };
                return Ok(ImportAction::Continue(Some(channel_result(result))));
            }
            HostFn::WsRecv => {
                // 先验证接收整帧所需的空间，成功后才允许宿主取出队首。
                let addr = args[0] as u32 as usize;
                let out = memory.get_mut(addr..).and_then(<[u8]>::first_chunk_mut)
                    .ok_or(Error::MemOob(addr))?;
                let result = (host.ws_recv)(out).map(|(src, len)| u32::from(src) | ((len as u32) << 8));
                return Ok(ImportAction::Continue(Some(channel_result(result))));
            }
            HostFn::Startup => {
                guest_buffer(memory, args[0], startup.len())?.copy_from_slice(startup);
            }
            HostFn::Read => {
                let n = input.len().min(args[1] as u32 as usize);
                if n != 0 {
                    let (bytes, rest) = input.split_at(n);
                    guest_buffer(memory, args[0], n)?.copy_from_slice(bytes);
                    input = rest;
                }
                return Ok(ImportAction::Continue(Some(n as u64)));
            }
            HostFn::Vfs => {
                use shared::app_fs as fs;
                let op = args[0] as u32;
                let path_len = args[2] as u32 as usize;
                let mut path = [0; fs::PATH_MAX];
                let op = u8::try_from(op).ok().filter(|op| {
                    matches!(
                        *op,
                        fs::READ
                            | fs::WRITE
                            | fs::LIST
                            | fs::SET_SYNC_CLASS
                            | fs::GET_SYNC_CLASS
                    )
                });
                let result = match (op, path.get_mut(..path_len)) {
                    (Some(op), Some(path)) => {
                        // 路径和数据可指向同一段来宾内存。先固定路径，再借出数据。
                        path.copy_from_slice(guest_buffer(memory, args[1], path_len)?);
                        let data = guest_buffer(memory, args[3], args[4] as u32 as usize)?;
                        (host.vfs)(op, path, data)
                    }
                    (Some(_), None) => Err(fs::NAME_TOO_LONG),
                    (None, _) => Err(fs::INVALID),
                };
                let value = match result {
                    Ok(n) => n as u32,
                    Err(err) => err.wrapping_neg(),
                };
                return Ok(ImportAction::Continue(Some(sext32(value))));
            }
            HostFn::Wasi(wfn) => {
                return match crate::wasm_wasi::call(
                    wfn,
                    args,
                    memory,
                    startup,
                    &mut input,
                    wasi_scratch,
                    wasi_fds,
                    &mut host,
                )? {
                    crate::wasm_wasi::WasiOutcome::Continue(v) => Ok(ImportAction::Continue(v)),
                    crate::wasm_wasi::WasiOutcome::Exit(code) => Ok(ImportAction::Exit(code)),
                };
            }
        }
        Ok(ImportAction::Continue(None))
    })
    .map_err(RunError::Execution);
    if uses_wasi {
        crate::wasm_wasi::close_all(wasi_scratch, wasi_fds);
    }
    exec_res
}

fn channel_result(result: Result<u32, shared::Error>) -> u64 {
    sext32(result.unwrap_or_else(|err| (err as u32).wrapping_neg()))
}

fn guest_buffer(memory: &mut [u8], address: u64, len: usize) -> Result<&mut [u8], Error> {
    let dst = address as u32 as usize;
    memory.get_mut(dst..).and_then(|tail| tail.get_mut(..len))
        .ok_or(Error::MemOob(dst))
}

/// 执行模块：入口 = 导出名 "run" 或 "_start"（否则首个 func 导出）。`import_call` 接收函数索引、
/// 实参和模块的线性内存。每个执行的 opcode 计数一次，入口结果为无值或单个 i32。
///
/// 值栈/线性内存由调用方切片提供（service-exec 放于 MM 可写区块）。
pub fn run<F>(
    module: &Module,
    buf: &[u8],
    vs: &mut [u64],
    mem: &mut [u8],
    mut import_call: F,
) -> Result<Execution, RunError>
where
    F: FnMut(usize, &[u64], &mut [u8]) -> Result<Option<u64>, Error>,
{
    let (entry, mem) = instantiate(module, buf, mem).map_err(RunError::Load)?;
    execute_inner(module, buf, vs, mem, entry, |idx, args, memory| {
        import_call(idx, args, memory).map(ImportAction::Continue)
    })
    .map_err(RunError::Execution)
}

fn instantiate<'m>(module: &Module, buf: &[u8], mem: &'m mut [u8]) -> Result<(usize, &'m mut [u8]), Error> {
    let declared = (module.mem_pages_min as usize).checked_mul(65536).ok_or(Error::MemOob(usize::MAX))?;
    let mem = mem.get_mut(..declared).ok_or(Error::MemOob(declared))?;
    instantiate_data(module, buf, mem)?;

    // 入口解析：优先匹配 "run"（sos-app）或 "_start"（WASI Preview 1），否则回落至首个 func 导出。
    let mut entry = None;
    for i in 0..module.n_exports {
        let e = &module.exports[i];
        if e.kind == 0 {
            let name = &e.name[..e.name_len];
            if name == b"run" || name == b"_start" {
                entry = Some(e.idx);
                break;
            }
            if entry.is_none() {
                entry = Some(e.idx);
            }
        }
    }
    let entry = entry.ok_or(Error::NoEntryPoint)?;
    if entry >= module.n_funcs || entry < module.n_imports {
        return Err(Error::BadCall(entry));
    }
    let entry_ft = &module.types[module.func_types[entry]];
    if entry_ft.n_params != 0 || !matches!(&entry_ft.results[..entry_ft.n_results], [] | [0x7f]) {
        return Err(Error::Malformed);
    }
    let entry_body = &module.code[entry - module.n_imports];
    if entry_body.n_locals > MAX_LOCALS {
        return Err(Error::TooComplex);
    }

    Ok((entry, mem))
}

fn block_arity(bt: u8, op: u8, pc: usize) -> Result<u8, Error> {
    match bt {
        0x40 => Ok(0),
        0x7F | 0x7E => Ok(1),
        _ => Err(Error::UnsupportedOpcode(op, pc)),
    }
}

fn execute_inner(
    module: &Module,
    buf: &[u8],
    vs: &mut [u64],
    mem: &mut [u8],
    entry: usize,
    mut import_call: impl FnMut(usize, &[u64], &mut [u8]) -> Result<ImportAction, Error>,
) -> Result<Execution, Error> {
    let entry_ft = &module.types[module.func_types[entry]];
    let entry_body = &module.code[entry - module.n_imports];
    let entry_locals = entry_body.n_locals;
    let mut globals = module.globals.map(|g| g.initial);
    let mut sp: usize = 0;
    let mut frames = [Frame {
        func: 0,
        pc: 0,
        base_sp: 0,
        func_label: 0,
        n_locals: 0,
        locals: [0; MAX_LOCALS],
    }; FRAME_DEPTH];
    let mut nf: usize = 1;
    frames[0] = Frame {
        func: entry,
        pc: 0,
        base_sp: 0,
        func_label: 0,
        n_locals: entry_locals,
        locals: [0; MAX_LOCALS],
    };
    let mut ctrls = [Ctrl {
        kind: 0,
        height: 0,
        start: 0,
        arity: 0,
    }; CTRL_DEPTH];
    let mut nc: usize = 1;
    ctrls[0] = Ctrl {
        kind: KIND_FUNC,
        height: 0,
        start: 0,
        arity: 0,
    };

    let mut pc = entry_body.body_off;
    let mut count: u64 = 0;

    loop {
        let op = *buf.get(pc).ok_or(Error::Malformed)?;
        count += 1;
        let next_pc = pc + op_len(buf, pc)?;
        let frame_idx = nf - 1;
        let n_locals = frames[frame_idx].n_locals;
        let mut jump: Option<usize> = None;

        match op {
            0x00 => return Err(Error::Trap),
            0x01 => {}
            0x02 | 0x03 => {
                let bt = *buf.get(pc + 1).ok_or(Error::Malformed)?;
                let arity = block_arity(bt, op, pc)?;
                if nc >= CTRL_DEPTH {
                    return Err(Error::TooComplex);
                }
                ctrls[nc] = Ctrl {
                    kind: if op == 0x02 { KIND_BLOCK } else { KIND_LOOP },
                    height: sp,
                    start: pc + 2,
                    arity: if op == 0x02 { arity } else { 0 },
                };
                nc += 1;
            }
            0x04 => {
                let bt = *buf.get(pc + 1).ok_or(Error::Malformed)?;
                let arity = block_arity(bt, op, pc)?;
                let cond = pop(vs, &mut sp)?;
                if nc >= CTRL_DEPTH {
                    return Err(Error::TooComplex);
                }
                ctrls[nc] = Ctrl {
                    kind: KIND_BLOCK,
                    height: sp,
                    start: pc + 2,
                    arity,
                };
                nc += 1;
                if cond == 0 {
                    jump = Some(matching_else_or_end(buf, pc + 2)?);
                }
            }
            0x05 => {
                jump = Some(matching_end(buf, pc + 1, 1)?);
            }
            0x11 => return Err(Error::UnsupportedOpcode(op, pc)),
            0x0B => {
                if nc == 0 {
                    return Err(Error::Malformed);
                }
                let c = ctrls[nc - 1];
                nc -= 1;
                if c.kind == KIND_FUNC {
                    match ret_from_func(module, vs, &mut sp, &mut frames, &mut nf)? {
                        Some(t) => jump = Some(t),
                        None => break,
                    }
                }
            }
            0x0C..=0x0F => {
                if op != 0x0D || pop(vs, &mut sp)? != 0 {
                    let mut o = pc + 1;
                    let depth = match op {
                        0x0E => branch_table(buf, &mut o, pop(vs, &mut sp)? as u32)? as usize,
                        0x0F => nc - 1 - frames[frame_idx].func_label,
                        _ => rd_u32(buf, &mut o)? as usize,
                    };
                    match do_br(
                        module,
                        buf,
                        depth,
                        pc,
                        &mut sp,
                        &mut ctrls,
                        &mut nc,
                        &mut frames,
                        &mut nf,
                        vs,
                    )? {
                        Some(t) => jump = Some(t),
                        None => break,
                    }
                }
            }
            0x10 => {
                let mut o = pc + 1;
                let fidx = rd_u32(buf, &mut o)? as usize;
                if fidx < module.n_imports {
                    // ---- import 桥接（D46 libos / A4 WASI 适配）----
                    let imp = &module.imports[fidx];
                    if imp.kind != 0 {
                        return Err(Error::UnsupportedImport(imp.kind));
                    }
                    let ft = &module.types[imp.type_idx];
                    if sp < ft.n_params {
                        return Err(Error::StackUnderflow);
                    }
                    let base = sp - ft.n_params;
                    let action = import_call(fidx, &vs[base..sp], mem)?;
                    sp = base;
                    match action {
                        ImportAction::Exit(code) => {
                            return Ok(Execution {
                                instructions: count,
                                status: code,
                            });
                        }
                        ImportAction::Continue(ret) => {
                            if ft.n_results == 1 {
                                push(vs, &mut sp, ret.ok_or(Error::Malformed)?)?;
                            } else if ret.is_some() {
                                return Err(Error::Malformed);
                            }
                        }
                    }
                } else {
                    if fidx >= module.n_funcs {
                        return Err(Error::BadCall(fidx));
                    }
                    if nf >= FRAME_DEPTH {
                        return Err(Error::CallDepth);
                    }
                    let ft = &module.types[module.func_types[fidx]];
                    let body = &module.code[fidx - module.n_imports];
                    let new_n_locals = ft.n_params + body.n_locals;
                    if new_n_locals > MAX_LOCALS {
                        return Err(Error::TooComplex);
                    }
                    if sp < ft.n_params {
                        return Err(Error::StackUnderflow);
                    }
                    let mut new_locals = [0u64; MAX_LOCALS];
                    for i in 0..ft.n_params {
                        new_locals[i] = vs[sp - ft.n_params + i];
                    }
                    sp -= ft.n_params;
                    frames[frame_idx].pc = next_pc;
                    frames[nf] = Frame {
                        func: fidx,
                        pc: 0,
                        base_sp: sp,
                        func_label: nc,
                        n_locals: new_n_locals,
                        locals: new_locals,
                    };
                    nf += 1;
                    ctrls[nc] = Ctrl {
                        kind: KIND_FUNC,
                        height: sp,
                        start: 0,
                        arity: 0,
                    };
                    nc += 1;
                    jump = Some(body.body_off);
                }
            }
            0x1A => {
                pop(vs, &mut sp)?;
            }
            0x1B => {
                let c = pop(vs, &mut sp)?;
                let b = pop(vs, &mut sp)?;
                let a = pop(vs, &mut sp)?;
                push(vs, &mut sp, if c != 0 { a } else { b })?;
            }
            0x20..=0x22 => {
                let mut o = pc + 1;
                let idx = rd_u32(buf, &mut o)? as usize;
                if idx >= n_locals {
                    return Err(Error::BadLocal(idx));
                }
                match op {
                    0x20 => push(vs, &mut sp, frames[frame_idx].locals[idx])?,
                    0x21 => frames[frame_idx].locals[idx] = pop(vs, &mut sp)?,
                    _ => {
                        let v = pop(vs, &mut sp)?;
                        frames[frame_idx].locals[idx] = v;
                        push(vs, &mut sp, v)?;
                    }
                }
            }
            0x23 | 0x24 => {
                let mut o = pc + 1;
                let idx = rd_u32(buf, &mut o)? as usize;
                if idx >= module.n_globals {
                    return Err(Error::BadGlobal(idx));
                }
                if op == 0x23 {
                    push(vs, &mut sp, globals[idx])?;
                } else if module.globals[idx].mutable {
                    globals[idx] = pop(vs, &mut sp)?;
                } else {
                    return Err(Error::BadGlobal(idx));
                }
            }
            0x28 | 0x29 | 0x2C..=0x37 | 0x3A..=0x3E => {
                let mut o = pc + 1;
                let _align = rd_u32(buf, &mut o)?; // 对齐忽略（MVP 原生访问语义）
                let offset = rd_u32(buf, &mut o)? as usize;
                match op {
                    0x28 => {
                        let ea = pop(vs, &mut sp)? as u32 as usize;
                        let addr = ea.checked_add(offset).ok_or(Error::MemOob(usize::MAX))?;
                        let end = addr.checked_add(4).ok_or(Error::MemOob(addr))?;
                        let b = mem.get(addr..end).ok_or(Error::MemOob(addr))?;
                        push(
                            vs,
                            &mut sp,
                            sext32(u32::from_le_bytes([b[0], b[1], b[2], b[3]])),
                        )?;
                    }
                    0x29 => {
                        let ea = pop(vs, &mut sp)? as u32 as usize;
                        let addr = ea.checked_add(offset).ok_or(Error::MemOob(usize::MAX))?;
                        let end = addr.checked_add(8).ok_or(Error::MemOob(addr))?;
                        let b = mem.get(addr..end).ok_or(Error::MemOob(addr))?;
                        let mut w = [0u8; 8];
                        w.copy_from_slice(b);
                        push(vs, &mut sp, u64::from_le_bytes(w))?;
                    }
                    0x2C | 0x30 => {
                        let ea = pop(vs, &mut sp)? as u32 as usize;
                        let addr = ea.checked_add(offset).ok_or(Error::MemOob(usize::MAX))?;
                        let b = *mem.get(addr).ok_or(Error::MemOob(addr))? as i8;
                        push(vs, &mut sp, (b as i64) as u64)?;
                    }
                    0x2D | 0x31 => {
                        let ea = pop(vs, &mut sp)? as u32 as usize;
                        let addr = ea.checked_add(offset).ok_or(Error::MemOob(usize::MAX))?;
                        let b = *mem.get(addr).ok_or(Error::MemOob(addr))?;
                        push(vs, &mut sp, b as u64)?;
                    }
                    0x2E | 0x32 => {
                        let ea = pop(vs, &mut sp)? as u32 as usize;
                        let addr = ea.checked_add(offset).ok_or(Error::MemOob(usize::MAX))?;
                        let end = addr.checked_add(2).ok_or(Error::MemOob(addr))?;
                        let b = mem.get(addr..end).ok_or(Error::MemOob(addr))?;
                        let v = i16::from_le_bytes([b[0], b[1]]);
                        push(vs, &mut sp, (v as i64) as u64)?;
                    }
                    0x2F | 0x33 => {
                        let ea = pop(vs, &mut sp)? as u32 as usize;
                        let addr = ea.checked_add(offset).ok_or(Error::MemOob(usize::MAX))?;
                        let end = addr.checked_add(2).ok_or(Error::MemOob(addr))?;
                        let b = mem.get(addr..end).ok_or(Error::MemOob(addr))?;
                        let v = u16::from_le_bytes([b[0], b[1]]);
                        push(vs, &mut sp, v as u64)?;
                    }
                    0x34 => {
                        let ea = pop(vs, &mut sp)? as u32 as usize;
                        let addr = ea.checked_add(offset).ok_or(Error::MemOob(usize::MAX))?;
                        let end = addr.checked_add(4).ok_or(Error::MemOob(addr))?;
                        let b = mem.get(addr..end).ok_or(Error::MemOob(addr))?;
                        let v = i32::from_le_bytes([b[0], b[1], b[2], b[3]]);
                        push(vs, &mut sp, (v as i64) as u64)?;
                    }
                    0x35 => {
                        let ea = pop(vs, &mut sp)? as u32 as usize;
                        let addr = ea.checked_add(offset).ok_or(Error::MemOob(usize::MAX))?;
                        let end = addr.checked_add(4).ok_or(Error::MemOob(addr))?;
                        let b = mem.get(addr..end).ok_or(Error::MemOob(addr))?;
                        let v = u32::from_le_bytes([b[0], b[1], b[2], b[3]]);
                        push(vs, &mut sp, v as u64)?;
                    }
                    0x36 | 0x3E => {
                        let val = pop(vs, &mut sp)? as u32;
                        let ea = pop(vs, &mut sp)? as u32 as usize;
                        let addr = ea.checked_add(offset).ok_or(Error::MemOob(usize::MAX))?;
                        let end = addr.checked_add(4).ok_or(Error::MemOob(addr))?;
                        let b = mem.get_mut(addr..end).ok_or(Error::MemOob(addr))?;
                        b.copy_from_slice(&val.to_le_bytes());
                    }
                    0x37 => {
                        let val = pop(vs, &mut sp)?;
                        let ea = pop(vs, &mut sp)? as u32 as usize;
                        let addr = ea.checked_add(offset).ok_or(Error::MemOob(usize::MAX))?;
                        let end = addr.checked_add(8).ok_or(Error::MemOob(addr))?;
                        let b = mem.get_mut(addr..end).ok_or(Error::MemOob(addr))?;
                        b.copy_from_slice(&val.to_le_bytes());
                    }
                    0x3B | 0x3D => {
                        let val = pop(vs, &mut sp)? as u16;
                        let ea = pop(vs, &mut sp)? as u32 as usize;
                        let addr = ea.checked_add(offset).ok_or(Error::MemOob(usize::MAX))?;
                        let end = addr.checked_add(2).ok_or(Error::MemOob(addr))?;
                        let b = mem.get_mut(addr..end).ok_or(Error::MemOob(addr))?;
                        b.copy_from_slice(&val.to_le_bytes());
                    }
                    _ => {
                        // 0x3A (i32.store8) | 0x3C (i64.store8)
                        let val = pop(vs, &mut sp)? as u32;
                        let ea = pop(vs, &mut sp)? as u32 as usize;
                        let addr = ea.checked_add(offset).ok_or(Error::MemOob(usize::MAX))?;
                        let b = mem.get_mut(addr).ok_or(Error::MemOob(addr))?;
                        *b = val as u8;
                    }
                }
            }
            0x3F => {
                // memory.size
                push(vs, &mut sp, (mem.len() / 65536) as u64)?;
            }
            0x40 => {
                // memory.grow: 固定线性内存上 delta==0 返回当前页数，否则返回 -1。
                let delta = pop(vs, &mut sp)? as u32;
                let res = if delta == 0 {
                    sext32((mem.len() / 65536) as u32)
                } else {
                    sext32(u32::MAX)
                };
                push(vs, &mut sp, res)?;
            }
            0x41 => {
                let mut o = pc + 1;
                let v = rd_i32(buf, &mut o)?;
                push(vs, &mut sp, sext32(v as u32))?;
            }
            0x42 => {
                let mut o = pc + 1;
                let v = rd_i64(buf, &mut o)?;
                push(vs, &mut sp, v as u64)?;
            }
            0x45 => {
                let a = pop(vs, &mut sp)?;
                push(vs, &mut sp, (a == 0) as u64)?;
            }
            0x46..=0x4F => {
                let b = pop(vs, &mut sp)?;
                let a = pop(vs, &mut sp)?;
                let r = match op {
                    0x46 => a == b,
                    0x47 => a != b,
                    0x48 => (a as i32) < (b as i32),
                    0x49 => (a as u32) < (b as u32),
                    0x4A => (a as i32) > (b as i32),
                    0x4B => (a as u32) > (b as u32),
                    0x4C => (a as i32) <= (b as i32),
                    0x4D => (a as u32) <= (b as u32),
                    0x4E => (a as i32) >= (b as i32),
                    _ => (a as u32) >= (b as u32),
                };
                push(vs, &mut sp, r as u64)?;
            }
            0x50 => {
                let a = pop(vs, &mut sp)?;
                push(vs, &mut sp, (a == 0) as u64)?;
            }
            0x51..=0x5A => {
                let b = pop(vs, &mut sp)?;
                let a = pop(vs, &mut sp)?;
                let r = match op {
                    0x51 => a == b,
                    0x52 => a != b,
                    0x53 => (a as i64) < (b as i64),
                    0x54 => a < b,
                    0x55 => (a as i64) > (b as i64),
                    0x56 => a > b,
                    0x57 => (a as i64) <= (b as i64),
                    0x58 => a <= b,
                    0x59 => (a as i64) >= (b as i64),
                    _ => a >= b,
                };
                push(vs, &mut sp, r as u64)?;
            }
            0x67..=0x78 => {
                let b = pop(vs, &mut sp)?;
                let r = match op {
                    0x67 => (b as u32).leading_zeros() as u64,
                    0x68 => (b as u32).trailing_zeros() as u64,
                    0x69 => (b as u32).count_ones() as u64,
                    _ => {
                        let a = pop(vs, &mut sp)?;
                        match op {
                            0x6A => sext32((a as u32).wrapping_add(b as u32)),
                            0x6B => sext32((a as u32).wrapping_sub(b as u32)),
                            0x6C => sext32((a as u32).wrapping_mul(b as u32)),
                            0x6D => {
                                if b as u32 == 0 {
                                    return Err(Error::Trap);
                                }
                                sext32((a as i32).checked_div(b as i32).ok_or(Error::Trap)? as u32)
                            }
                            0x6E => {
                                if b as u32 == 0 {
                                    return Err(Error::Trap);
                                }
                                sext32((a as u32) / (b as u32))
                            }
                            0x6F => {
                                if b as u32 == 0 {
                                    return Err(Error::Trap);
                                }
                                sext32((a as i32).wrapping_rem(b as i32) as u32)
                            }
                            0x70 => {
                                if b as u32 == 0 {
                                    return Err(Error::Trap);
                                }
                                sext32((a as u32) % (b as u32))
                            }
                            0x71 => sext32((a as u32) & (b as u32)),
                            0x72 => sext32((a as u32) | (b as u32)),
                            0x73 => sext32((a as u32) ^ (b as u32)),
                            0x74 => sext32((a as u32).wrapping_shl(b as u32 & 31)),
                            0x75 => sext32(((a as i32) >> (b as u32 & 31)) as u32),
                            0x76 => sext32((a as u32) >> (b as u32 & 31)),
                            0x77 => sext32((a as u32).rotate_left(b as u32 & 31)),
                            _ => sext32((a as u32).rotate_right(b as u32 & 31)),
                        }
                    }
                };
                push(vs, &mut sp, r)?;
            }
            0x79..=0x8A => {
                let b = pop(vs, &mut sp)?;
                let r = match op {
                    0x79 => (b as u64).leading_zeros() as u64,
                    0x7A => (b as u64).trailing_zeros() as u64,
                    0x7B => (b as u64).count_ones() as u64,
                    _ => {
                        let a = pop(vs, &mut sp)?;
                        match op {
                            0x7C => a.wrapping_add(b),
                            0x7D => a.wrapping_sub(b),
                            0x7E => a.wrapping_mul(b),
                            0x7F => {
                                if b == 0 {
                                    return Err(Error::Trap);
                                }
                                (a as i64).checked_div(b as i64).ok_or(Error::Trap)? as u64
                            }
                            0x80 => {
                                if b == 0 {
                                    return Err(Error::Trap);
                                }
                                a / b
                            }
                            0x81 => {
                                if b == 0 {
                                    return Err(Error::Trap);
                                }
                                (a as i64).wrapping_rem(b as i64) as u64
                            }
                            0x82 => {
                                if b == 0 {
                                    return Err(Error::Trap);
                                }
                                a % b
                            }
                            0x83 => a & b,
                            0x84 => a | b,
                            0x85 => a ^ b,
                            0x86 => a.wrapping_shl(b as u32 & 63),
                            0x87 => ((a as i64) >> (b as u32 & 63)) as u64,
                            0x88 => a >> (b as u32 & 63),
                            0x89 => a.rotate_left(b as u32 & 63),
                            _ => a.rotate_right(b as u32 & 63),
                        }
                    }
                };
                push(vs, &mut sp, r)?;
            }
            0xA7 => {
                // i32.wrap_i64
                let a = pop(vs, &mut sp)?;
                push(vs, &mut sp, sext32(a as u32))?;
            }
            0xAC => {
                // i64.extend_i32_s
                let a = pop(vs, &mut sp)?;
                push(vs, &mut sp, sext32(a as u32))?;
            }
            0xAD => {
                // i64.extend_i32_u
                let a = pop(vs, &mut sp)?;
                push(vs, &mut sp, (a as u32) as u64)?;
            }
            0xC0 => {
                let a = pop(vs, &mut sp)?;
                push(vs, &mut sp, sext32((a as i8 as i32) as u32))?;
            }
            0xC1 => {
                let a = pop(vs, &mut sp)?;
                push(vs, &mut sp, sext32((a as i16 as i32) as u32))?;
            }
            0xC2 => {
                let a = pop(vs, &mut sp)?;
                push(vs, &mut sp, (a as i8 as i64) as u64)?;
            }
            0xC3 => {
                let a = pop(vs, &mut sp)?;
                push(vs, &mut sp, (a as i16 as i64) as u64)?;
            }
            0xC4 => {
                let a = pop(vs, &mut sp)?;
                push(vs, &mut sp, (a as i32 as i64) as u64)?;
            }
            other => return Err(Error::UnknownOpcode(other, pc)),
        }

        pc = match jump {
            Some(t) => t,
            None => next_pc,
        };
    }
    // ret_from_func 将入口声明的返回值放回栈底。
    let status = if entry_ft.n_results == 0 { 0 } else { pop(vs, &mut sp)? as u32 };
    Ok(Execution { instructions: count, status })
}

#[cfg(test)]
mod tests {
    use super::*;
    extern crate std;
    use std::{vec, vec::Vec};

    fn run_io(
        module: &Module,
        buf: &[u8],
        vs: &mut [u64],
        mem: &mut [u8],
        startup: &[u8; shared::startup::SIZE],
        input: &[u8],
        mut vfs: impl FnMut(u8, &[u8], &mut [u8]) -> Result<usize, u32>,
        mut print: impl FnMut(u8),
    ) -> Result<Execution, RunError> {
        run_app(module, buf, vs, mem, startup, input, AppHost {
            vfs: &mut vfs,
            print: &mut print,
            monotonic_ticks: &mut || panic!("unexpected clock call"),
            yield_now: &mut || panic!("unexpected yield"),
            ws_send: &mut |_, _| panic!("unexpected send"),
            ws_recv: &mut |_| panic!("unexpected receive"),
        })
    }

    fn no_vfs(_: u8, _: &[u8], _: &mut [u8]) -> Result<usize, u32> {
        panic!("unexpected VFS call")
    }

    /// 测试模块字节（与 crates/boot/run.sh 的 printf 生成**逐字节互指**，
    /// 与 sos_services::exec_protocol::{MODULE_LEN, EXPECTED_INSTRUCTIONS}
    /// 互指；勿单独改一边）。128 字节；语义：import env.print(i32) →
    /// 循环 load8_u 打印线性内存 "WASM"（数据段 @0）→ 6*7=42 → div/rem
    /// 打印 "42"。逐字段说明见 run.sh。
    const TEST_MODULE: [u8; 131] = [
        0x00, 0x61, 0x73, 0x6D, // magic \0asm
        0x01, 0x00, 0x00, 0x00, // version 1
        0x01, 0x08, 0x02, // type: 2×
        0x60, 0x01, 0x7F, 0x00, // type 0: (i32)->()（import print 签名）
        0x60, 0x00, 0x00, // type 1: ()->()（run 签名）
        0x02, 0x0D, 0x01, // import: 1×
        0x03, 0x65, 0x6E, 0x76, // "env"
        0x05, 0x70, 0x72, 0x69, 0x6E, 0x74, // "print"
        0x00, 0x00, // func, type 0
        0x03, 0x02, 0x01, 0x01, // function: 1×, type 1（() -> ()）
        0x05, 0x03, 0x01, 0x00, 0x01, // memory: 1×, min 1 page
        0x07, 0x07, 0x01, 0x03, 0x72, 0x75, 0x6E, 0x00, 0x01, // export "run" = func 1
        0x0A, 0x42, 0x01, 0x40, // code: 1 body, 64B
        0x01, 0x01, 0x7F, // locals: 1× i32
        0x41, 0x00, // i32.const 0
        0x21, 0x00, // local.set 0
        0x02, 0x40, // block
        0x03, 0x40, // loop
        0x20, 0x00, // local.get 0
        0x41, 0x04, // i32.const 4
        0x4F, // i32.ge_u
        0x0D, 0x01, // br_if 1（i>=4 -> 出 block）
        0x20, 0x00, // local.get 0
        0x2D, 0x00, 0x00, // i32.load8_u @i
        0x10, 0x00, // call 0（import print）
        0x20, 0x00, // local.get 0
        0x41, 0x01, // i32.const 1
        0x6A, // i32.add
        0x21, 0x00, // local.set 0
        0x0C, 0x00, // br 0（回 loop）
        0x0B, // end loop
        0x0B, // end block
        0x41, 0x06, // i32.const 6
        0x41, 0x07, // i32.const 7
        0x6C, // i32.mul（42）
        0x21, 0x00, // local.set 0
        0x20, 0x00, // local.get 0
        0x41, 0x0A, // i32.const 10
        0x6E, // i32.div_u（4）
        0x41, 0x30, // i32.const 48
        0x6A, // i32.add（'4'）
        0x10, 0x00, // call 0
        0x20, 0x00, // local.get 0
        0x41, 0x0A, // i32.const 10
        0x6F, // i32.rem_u（2）
        0x41, 0x30, // i32.const 48
        0x6A, // i32.add（'2'）
        0x10, 0x00, // call 0
        0x0B, // end func
        0x0B, 0x0A, 0x01, 0x00, // data: 1 seg, memidx 0
        0x41, 0x00, 0x0B, // offset: i32.const 0
        0x04, 0x57, 0x41, 0x53, 0x4D, // "WASM"
    ];

    fn push_u32_leb(out: &mut Vec<u8>, mut value: u32) {
        loop {
            let mut byte = (value & 0x7f) as u8;
            value >>= 7;
            if value != 0 {
                byte |= 0x80;
            }
            out.push(byte);
            if value == 0 {
                break;
            }
        }
    }

    fn push_i64_leb(out: &mut Vec<u8>, mut value: i64) {
        loop {
            let mut byte = (value as u8) & 0x7f;
            value >>= 7;
            let done = (value == 0 && byte & 0x40 == 0) || (value == -1 && byte & 0x40 != 0);
            if !done {
                byte |= 0x80;
            }
            out.push(byte);
            if done {
                break;
            }
        }
    }

    fn push_section(module: &mut Vec<u8>, id: u8, payload: &[u8]) {
        module.push(id);
        push_u32_leb(module, payload.len() as u32);
        module.extend_from_slice(payload);
    }

    // run() 调用 startup(dst)，再把刚复制的第一个字节交给 print。
    fn startup_module(startup_index: usize, dst: usize) -> Vec<u8> {
        let mut module = b"\0asm\x01\0\0\0".to_vec();
        push_section(&mut module, 1, &[2, 0x60, 1, 0x7f, 0, 0x60, 0, 0]);
        let mut imports = vec![2];
        for index in 0..2 {
            let field: &[u8] = if index == startup_index { b"startup" } else { b"print" };
            imports.extend_from_slice(b"\x03env");
            imports.push(field.len() as u8);
            imports.extend_from_slice(field);
            imports.extend_from_slice(&[0, 0]); // func, type 0
        }
        push_section(&mut module, 2, &imports);
        push_section(&mut module, 3, &[1, 1]);
        push_section(&mut module, 5, &[1, 0, 1]); // 1 页内存
        push_section(&mut module, 7, b"\x01\x03run\0\x02");
        let mut body = vec![0, 0x41];
        push_i64_leb(&mut body, dst as i64);
        body.extend_from_slice(&[0x10, startup_index as u8, 0x41]);
        push_i64_leb(&mut body, dst as i64);
        body.extend_from_slice(&[0x2d, 0, 0, 0x10, (1 - startup_index) as u8, 0x0b]);
        let mut code = vec![1, body.len() as u8];
        code.extend_from_slice(&body);
        push_section(&mut module, 10, &code);
        module
    }

    #[test]
    fn startup_import_copies_the_snapshot_in_either_import_order() {
        let mut snapshot = [b'x'; shared::startup::SIZE];
        snapshot[0] = b'A';
        let dst = 65536 - snapshot.len();
        for index in [0, 1] {
            let bytes = startup_module(index, dst);
            let module = parse(&bytes).unwrap();
            let mut mem = vec![0; 65536];
            let mut output = Vec::new();
            run_io(&module, &bytes, &mut [0; 8], &mut mem, &snapshot, &[], no_vfs, |b| output.push(b)).unwrap();
            assert_eq!(output, b"A");
            assert_eq!(&mem[dst..], &snapshot);
        }
    }

    #[test]
    fn startup_import_rejects_unknown_bindings_and_writes_beyond_declared_memory() {
        let snapshot = [0; shared::startup::SIZE];
        let dst = 65536 - snapshot.len() + 1;
        let bytes = startup_module(0, dst);
        let module = parse(&bytes).unwrap();
        // 宿主分配的末尾有额外空间，模块自己声明的内存仍只有一页。
        let mut mem = vec![0xcc; 65537];
        let mut execute = |m: &Module| {
            run_io(m, &bytes, &mut [0; 8], &mut mem, &snapshot, &[], no_vfs, |_| panic!("unexpected print"))
        };
        for (owner, field, ty) in [(b'z', b's', 0), (b'e', b'z', 0), (b'e', b's', 1)] {
            let mut invalid = parse(&bytes).unwrap();
            invalid.imports[0].module[0] = owner;
            invalid.imports[0].field[0] = field;
            invalid.imports[0].type_idx = ty;
            assert_eq!(execute(&invalid), Err(RunError::Load(Error::UnboundImport(0))));
        }
        assert_eq!(execute(&module), Err(RunError::Execution(Error::MemOob(dst))));
        assert!(mem.iter().all(|byte| *byte == 0xcc));
    }

    // 将 yield 前后读到的两个 i64 直接存入来宾线性内存。
    fn scheduling_module() -> Vec<u8> {
        let mut module = b"\0asm\x01\0\0\0".to_vec();
        push_section(&mut module, 1, &[2, 0x60, 0, 1, 0x7e, 0x60, 0, 0]);
        push_section(&mut module, 2, b"\x02\x03env\x0fmonotonic_ticks\0\0\x03env\x09yield_now\0\x01");
        push_section(&mut module, 3, &[1, 1]);
        push_section(&mut module, 5, &[1, 0, 1]);
        push_section(&mut module, 7, b"\x01\x03run\0\x02");
        let body = [
            0, 0x41, 0, 0x10, 0, 0x37, 3, 0, // i64.store(0, monotonic_ticks())
            0x10, 1,                         // yield_now()
            0x41, 8, 0x10, 0, 0x37, 3, 0,    // i64.store(8, monotonic_ticks())
            0x0b,
        ];
        let mut code = vec![1, body.len() as u8];
        code.extend_from_slice(&body);
        push_section(&mut module, 10, &code);
        module
    }

    #[test]
    fn scheduling_imports_return_full_ticks_and_yield_in_order() {
        let bytes = scheduling_module();
        let module = parse(&bytes).unwrap();
        let mut mem = vec![0; 65536];
        let ticks = [0xffff_fff0u64, 0x1_0000_0010];
        let mut times = ticks.into_iter();
        let events = core::cell::RefCell::new(Vec::new());
        run_app(&module, &bytes, &mut [0; 8], &mut mem, &[0; shared::startup::SIZE], &[], AppHost {
            vfs: &mut no_vfs,
            print: &mut |_| panic!("unexpected print"),
            monotonic_ticks: &mut || {
                events.borrow_mut().push("time");
                times.next().unwrap()
            },
            yield_now: &mut || events.borrow_mut().push("yield"),
            ws_send: &mut |_, _| panic!("unexpected send"),
            ws_recv: &mut |_| panic!("unexpected receive"),
        }).unwrap();
        assert_eq!(events.into_inner(), ["time", "yield", "time"]);
        assert_eq!(&mem[..8], &ticks[0].to_le_bytes());
        assert_eq!(&mem[8..16], &ticks[1].to_le_bytes());
    }

    #[test]
    fn rejects_wrong_scheduling_signatures_before_running_guest() {
        let bytes = scheduling_module();
        for index in [0, 1] {
            let mut module = parse(&bytes).unwrap();
            if index == 0 {
                module.types[0].results[0] = 0x7f; // clock returning i32
            } else {
                module.imports[1].type_idx = 0; // yield returning i64
            }
            assert_eq!(run_io(&module, &bytes, &mut [], &mut [], &[0; shared::startup::SIZE], &[],
                              no_vfs, |_| panic!("unexpected print")), Err(RunError::Load(Error::UnboundImport(index))));
        }
    }

    // 依次调用指定的 i32 宿主函数，将每次的结果交给 print。
    fn io_module<const N: usize>(field: &[u8], calls: &[[u32; N]]) -> Vec<u8> {
        io_program(field, calls, &[])
    }

    fn io_program<const N: usize>(field: &[u8], calls: &[[u32; N]], before_print: &[u8]) -> Vec<u8> {
        let mut module = b"\0asm\x01\0\0\0".to_vec();
        let mut types = vec![3, 0x60, N as u8];
        types.extend_from_slice(&[0x7f; N]);
        types.extend_from_slice(&[1, 0x7f, 0x60, 1, 0x7f, 0, 0x60, 0, 0]);
        push_section(&mut module, 1, &types);
        let mut imports = b"\x02\x03env".to_vec();
        imports.push(field.len() as u8);
        imports.extend_from_slice(field);
        imports.extend_from_slice(b"\0\0\x03env\x05print\0\x01");
        push_section(&mut module, 2, &imports);
        push_section(&mut module, 3, &[1, 2]);
        push_section(&mut module, 5, &[1, 0, 1]);
        push_section(&mut module, 7, b"\x01\x03run\0\x02");
        let mut body = vec![0];
        for args in calls {
            for &arg in args {
                body.push(0x41);
                push_i64_leb(&mut body, i64::from(arg as i32));
            }
            body.extend_from_slice(&[0x10, 0]);
            body.extend_from_slice(before_print);
            body.extend_from_slice(&[0x10, 1]);
        }
        body.push(0x0b);
        let mut code = vec![1];
        push_u32_leb(&mut code, body.len() as u32);
        code.extend_from_slice(&body);
        push_section(&mut module, 10, &code);
        module
    }

    fn run_channel(
        bytes: &[u8],
        mem: &mut [u8],
        mut send: impl FnMut(u8, &[u8]) -> Result<(), shared::Error>,
        mut recv: impl FnMut(&mut [u8; shared::WS_FRAME_MAX]) -> Result<(u8, usize), shared::Error>,
    ) -> (Result<Execution, RunError>, Vec<u8>) {
        let module = parse(bytes).unwrap();
        let mut results = Vec::new();
        let status = run_app(&module, bytes, &mut [0; 8], mem, &[0; shared::startup::SIZE], &[], AppHost {
            vfs: &mut no_vfs,
            print: &mut |b| results.push(b),
            monotonic_ticks: &mut || panic!("unexpected clock call"),
            yield_now: &mut || panic!("unexpected yield"),
            ws_send: &mut send,
            ws_recv: &mut recv,
        });
        (status, results)
    }

    #[test]
    fn ws_send_preserves_frame_bytes_and_rejects_invalid_arguments() {
        let calls = [[1, 65504, 32], [1, 65535, 1], [257, 0, 1], [1, 0, 0], [1, 0, 33]];
        let module = io_module(b"ws_send", &calls);
        let frame: [u8; shared::WS_FRAME_MAX] = core::array::from_fn(|i| i as u8);
        let mut mem = vec![0; 65536];
        mem[65504..].copy_from_slice(&frame);
        let mut sent = Vec::new();
        let (status, results) = run_channel(&module, &mut mem, |dst, data| {
            assert_eq!(dst, 1);
            sent.push(data.to_vec());
            if sent.len() == 1 { Ok(()) } else { Err(shared::Error::QueueFull) }
        }, |_| panic!("unexpected receive"));
        status.unwrap();
        assert_eq!(sent, [frame.to_vec(), vec![31]]);
        let invalid = (shared::Error::InvalidArg as u8).wrapping_neg();
        assert_eq!(results, [0, (shared::Error::QueueFull as u8).wrapping_neg(), invalid, invalid, invalid]);
    }

    #[test]
    fn ws_recv_returns_source_and_length_and_preserves_other_bytes() {
        let mut mem = vec![0xcc; 65536];
        // i32.eq compares the entire guest result with (3 << 8) | 7.
        let module = io_program(b"ws_recv", &[[65504]], &[0x41, 0x87, 0x06, 0x46]);
        let (status, results) = run_channel(&module, &mut mem, |_, _| panic!("unexpected send"), |frame| {
            frame[..3].copy_from_slice(b"\xff\0x");
            Ok((7, 3))
        });
        status.unwrap();
        assert_eq!(results, [1]);
        assert_eq!(&mem[65504..65507], b"\xff\0x");
        assert!(mem[65507..].iter().all(|&b| b == 0xcc));

        let before = mem.clone();
        let module = io_module(b"ws_recv", &[[65504]]);
        let (status, results) = run_channel(&module, &mut mem, |_, _| panic!("unexpected send"),
                                            |_| Err(shared::Error::NoData));
        status.unwrap();
        assert_eq!(results, [(shared::Error::NoData as u8).wrapping_neg()]);
        assert_eq!(mem, before);
    }

    #[test]
    fn channel_calls_check_guest_ranges_before_send_or_dequeue() {
        // 物理缓冲还有一字节，来宾声明的范围到 65536 为止。
        let mut mem = vec![0xcc; 65537];
        for (module, addr) in [
            (io_module(b"ws_send", &[[1, 65535, 2]]), 65535),
            (io_module(b"ws_recv", &[[65505]]), 65505),
        ] {
            let (status, _) = run_channel(&module, &mut mem,
                |_, _| panic!("sent invalid frame"), |_| panic!("dequeued before checking destination"));
            assert_eq!(status, Err(RunError::Execution(Error::MemOob(addr))));
        }
        for module in [io_module(b"ws_send", &[[0, 1]]), io_module(b"ws_recv", &[[0, 0]])] {
            let (status, _) = run_channel(&module, &mut mem,
                |_, _| panic!("bad send signature"), |_| panic!("bad receive signature"));
            assert_eq!(status, Err(RunError::Load(Error::UnboundImport(0))));
        }
        assert!(mem.iter().all(|&b| b == 0xcc));
    }

    #[test]
    fn reads_stdin_in_chunks_until_eof_and_resets_on_launch() {
        let bytes = io_module(b"read", &[[u32::MAX, 0], [0, 2], [65535, 4], [u32::MAX, 4]]);
        let module = parse(&bytes).unwrap();
        for input in [b"abc", b"XYZ"] {
            let mut counts = Vec::new();
            let mut mem = vec![0; 65536];
            run_io(&module, &bytes, &mut [0; 8], &mut mem, &[0; shared::startup::SIZE], input, no_vfs,
                    |n| counts.push(n)).unwrap();
            assert_eq!(counts, [0, 2, 1, 0]);
            assert_eq!(&mem[..2], &input[..2]);
            assert_eq!(mem[65535], input[2]);
        }
    }

    #[test]
    fn rejects_a_wrong_read_signature_or_destination_before_writing() {
        let bytes = io_module(b"read", &[[65535, 2]]);
        let mut module = parse(&bytes).unwrap();
        let mut mem = vec![0; 65537];
        let mut execute = |module: &Module| {
            run_io(module, &bytes, &mut [0; 8], &mut mem, &[0; shared::startup::SIZE], b"ab", no_vfs,
                    |_| panic!("unexpected print"))
        };
        assert_eq!(execute(&module), Err(RunError::Execution(Error::MemOob(65535))));
        module.imports[0].type_idx = 1;
        assert_eq!(execute(&module), Err(RunError::Load(Error::UnboundImport(0))));
        assert_eq!(&mem[65535..], &[0, 0]);
    }

    #[test]
    fn vfs_passes_guest_bytes_and_snapshots_overlapping_paths() {
        use shared::app_fs::{LIST, NO_SPACE, READ, WRITE};
        let calls = [
            [WRITE as u32, 0, 2, 2, 3],
            [WRITE as u32, 0, 2, 65536, 0],
            [LIST as u32, 0, 2, 65536, 0],
            [READ as u32, 0, 2, 0, 3],
        ];
        let bytes = io_module(b"vfs", &calls);
        let module = parse(&bytes).unwrap();
        let mut mem = vec![0; 65536];
        mem[..5].copy_from_slice(b"/p\0\xff!");
        let mut returns = Vec::new();
        run_io(
            &module, &bytes, &mut [0; 8], &mut mem, &[0; shared::startup::SIZE], &[],
            |op, path, data| {
                assert_eq!(path, b"/p");
                match op {
                    WRITE => {
                        assert!(data.is_empty() || data == b"\0\xff!");
                        Ok(data.len())
                    }
                    LIST => Err(NO_SPACE),
                    READ => {
                        data.copy_from_slice(b"new");
                        assert_eq!(path, b"/p");
                        Ok(data.len())
                    }
                    _ => unreachable!(),
                }
            },
            |byte| returns.push(byte),
        ).unwrap();
        assert_eq!(returns, [3, 0, NO_SPACE.wrapping_neg() as u8, 3]);
        assert_eq!(&mem[..3], b"new");
    }

    #[test]
    fn vfs_dispatches_sync_class_opcodes() {
        use shared::app_fs::{GET_SYNC_CLASS, SET_SYNC_CLASS, SYNC_CLASS_LOCAL_ONLY};
        let calls = [
            [SET_SYNC_CLASS as u32, 0, 11, 16, 1],
            [GET_SYNC_CLASS as u32, 0, 11, 0, 0],
        ];
        let bytes = io_module(b"vfs", &calls);
        let module = parse(&bytes).unwrap();
        let mut mem = vec![0; 65536];
        mem[..11].copy_from_slice(b"/data/cache");
        mem[16] = SYNC_CLASS_LOCAL_ONLY as u8;
        let mut marked = false;
        let mut returns = Vec::new();
        run_io(
            &module, &bytes, &mut [0; 8], &mut mem, &[0; shared::startup::SIZE], &[],
            |op, path, data| {
                assert_eq!(path, b"/data/cache");
                match op {
                    SET_SYNC_CLASS => {
                        assert_eq!(data, &[1]);
                        marked = true;
                        Ok(0)
                    }
                    GET_SYNC_CLASS => {
                        assert!(data.is_empty());
                        Ok(usize::from(marked))
                    }
                    _ => unreachable!(),
                }
            },
            |byte| returns.push(byte),
        ).unwrap();
        assert_eq!(returns, [0, 1]);
    }

    #[test]
    fn rejects_invalid_vfs_ranges_signatures_and_opcodes_before_calling_host() {
        use shared::app_fs::{INVALID, NAME_TOO_LONG, PATH_MAX, READ};
        let read = READ as u32;
        let startup = [0; shared::startup::SIZE];
        let mut mem = vec![0xcc; 65537];
        for args in [[read, 65535, 2, 0, 1], [read, 0, 1, 65535, 2]] {
            let bytes = io_module(b"vfs", &[args]);
            let module = parse(&bytes).unwrap();
            let res = run_io(&module, &bytes, &mut [0; 8], &mut mem, &startup, &[], no_vfs, |_| {});
            assert_eq!(res, Err(RunError::Execution(Error::MemOob(65535))));
        }
        let bytes = io_module(b"vfs", &[
            [read, 0, PATH_MAX as u32 + 1, 0, 0], [0x100 + read, 0, 1, 0, 0],
        ]);
        let mut module = parse(&bytes).unwrap();
        let mut returns = Vec::new();
        run_io(&module, &bytes, &mut [0; 8], &mut mem, &startup, &[], no_vfs, |b| returns.push(b)).unwrap();
        assert_eq!(returns, [NAME_TOO_LONG.wrapping_neg() as u8, INVALID.wrapping_neg() as u8]);
        module.types[0].params[4] = 0x7e;
        let res = run_io(&module, &bytes, &mut [0; 8], &mut mem, &startup, &[], no_vfs, |_| {});
        assert_eq!(res, Err(RunError::Load(Error::UnboundImport(0))));
        assert!(mem.iter().all(|byte| *byte == 0xcc));
    }

    #[test]
    fn branch_table_dispatches_to_blocks_loops_and_default() {
        let mut module = b"\0asm\x01\0\0\0".to_vec();
        push_section(&mut module, 1, &[2, 0x60, 1, 0x7f, 0, 0x60, 0, 0]);
        push_section(&mut module, 2, b"\x01\x03env\x05print\0\0");
        push_section(&mut module, 3, &[1, 1]);
        push_section(&mut module, 7, b"\x01\x03run\0\x01");
        let mut body = vec![
            1, 1, 0x7f, // 一个 i32 计数器
            0x03, 0x40, 0x02, 0x40, // loop { block {
            0x20, 0, 0x41, 1, 0x6a, 0x22, 0, // ++counter
            0x41, 20, 0x49, // counter < 20
            0x0e, 1, 0, 1, // false → 退出 block；true → 重回 loop
            0x0b, 0x0b, 0x20, 0, 0x10, 0, // } } print(counter)
        ];
        for index in [0, 1, 2, -1] {
            body.extend_from_slice(&[0x02, 0x40, 0x02, 0x40, 0x02, 0x40, 0x41]);
            push_i64_leb(&mut body, index);
            body.extend_from_slice(&[
                0x0e, 2, 0, 1, 2, // 选第 0、1 个或默认的第 2 层 block
                0x0b, 0x41, 7, 0x10, 0, // } print(7)
                0x0b, 0x41, 8, 0x10, 0, // } print(8)
                0x0b,
            ]);
        }
        body.push(0x0b);
        let mut code = vec![1];
        push_u32_leb(&mut code, body.len() as u32);
        code.extend_from_slice(&body);
        push_section(&mut module, 10, &code);
        let parsed = parse(&module).unwrap();
        let mut out = Vec::new();
        run(&parsed, &module, &mut [0; 8], &mut [], |_, args, _| {
            out.push(args[0]);
            Ok(None)
        }).unwrap();
        assert_eq!(out, [20, 7, 8, 8]);
        assert_eq!(op_len(&[0x0e, 1, 0], 0), Err(Error::Malformed));
    }

    // 把 global 的初值传给宿主，赋值 9 后再传一次。
    fn global_module(ty: u8, mutable: u8, value_op: u8, index: u8) -> Vec<u8> {
        let mut module = b"\0asm\x01\0\0\0".to_vec();
        push_section(&mut module, 1, &[2, 0x60, 1, ty, 0, 0x60, 0, 0]);
        push_section(&mut module, 2, b"\x01\x03env\x07capture\0\0");
        push_section(&mut module, 3, &[1, 1]);
        push_section(&mut module, 6, &[1, ty, mutable, value_op, 0x7f, 0x0b]);
        push_section(&mut module, 7, b"\x01\x03run\0\x01");
        let body = [0, 0x23, index, 0x10, 0, value_op, 9, 0x24, index, 0x23, index, 0x10, 0, 0x0b];
        let mut code = vec![1, body.len() as u8];
        code.extend_from_slice(&body);
        push_section(&mut module, 10, &code);
        module
    }

    #[test]
    fn integer_globals_are_initialized_for_each_instance() {
        for (ty, value_op) in [(0x7f, 0x41), (0x7e, 0x42)] {
            let bytes = global_module(ty, 1, value_op, 0);
            let module = parse(&bytes).unwrap();
            for _ in 0..2 {
                let mut values = Vec::new();
                run(&module, &bytes, &mut [0; 8], &mut [], |_, args, _| {
                    values.push(args[0]);
                    Ok(None)
                }).unwrap();
                assert_eq!(values, [u64::MAX, 9]);
            }
        }
    }

    #[test]
    fn rejects_invalid_global_access_and_initializers() {
        for (mutable, index) in [(0, 0), (1, 1)] {
            let bytes = global_module(0x7f, mutable, 0x41, index);
            let module = parse(&bytes).unwrap();
            let result = run(&module, &bytes, &mut [0; 8], &mut [], |_, _, _| Ok(None));
            assert_eq!(result, Err(RunError::Execution(Error::BadGlobal(index as usize))));
        }
        for (mutable, value_op) in [(2, 0x41), (1, 0x42)] {
            assert_eq!(parse(&global_module(0x7f, mutable, value_op, 0)), Err(Error::Malformed));
        }
    }

    fn run_entry(results: &[u8], bodies: &[&[u8]]) -> Result<Execution, RunError> {
        let mut bytes = b"\0asm\x01\0\0\0".to_vec();
        let mut ty = vec![1, 0x60, 0, results.len() as u8];
        ty.extend_from_slice(results);
        push_section(&mut bytes, 1, &ty);
        let mut funcs = vec![bodies.len() as u8];
        funcs.resize(1 + bodies.len(), 0);
        push_section(&mut bytes, 3, &funcs);
        push_section(&mut bytes, 7, b"\x01\x03run\0\0");
        let mut code = vec![bodies.len() as u8];
        for body in bodies {
            push_u32_leb(&mut code, body.len() as u32 + 1);
            code.push(0); // 无局部变量
            code.extend_from_slice(body);
        }
        push_section(&mut bytes, 10, &code);
        let module = parse(&bytes).map_err(RunError::Load)?;
        run(&module, &bytes, &mut [0; 8], &mut [], |_, _, _| panic!("unexpected import"))
    }

    #[test]
    fn entry_end_return_and_branch_preserve_i32_status_bits() {
        assert_eq!(run_entry(&[], &[&[0x0b]]), Ok(Execution { instructions: 1, status: 0 }));
        assert_eq!(run_entry(&[0x7f], &[&[0x41, 0x7f, 0x0b]]),
                   Ok(Execution { instructions: 2, status: u32::MAX }));
        for exit in [&[0x0f][..], &[0x0c, 1]] {
            let mut body = vec![0x02, 0x40, 0x41]; // block; i32.const
            push_i64_leb(&mut body, i64::from(i32::MIN));
            body.extend_from_slice(exit); // return 或 br 到当前函数标签
            body.extend_from_slice(&[0x0b, 0x00, 0x0b]);
            assert_eq!(run_entry(&[0x7f], &[&body]), Ok(Execution { instructions: 3, status: 0x8000_0000 }));
        }
    }

    #[test]
    fn nested_returns_stop_at_the_current_function_label() {
        // run 调用函数 1，在它返回后加 1。
        let caller = [0x10, 1, 0x41, 1, 0x6a, 0x0b];
        let callee = [0x02, 0x40, 0x41, 9, 0x0f, 0x0b, 0x00, 0x0b];
        assert_eq!(run_entry(&[0x7f], &[&caller, &callee]), Ok(Execution { instructions: 7, status: 10 }));
        let escape = [0x41, 9, 0x0c, 1, 0x0b];
        assert_eq!(run_entry(&[0x7f], &[&caller, &escape]), Err(RunError::Execution(Error::BadLabel(1))));
    }

    #[test]
    fn entry_status_rejects_unsupported_types_and_execution_errors() {
        for results in [&[0x7e][..], &[0x7f, 0x7f]] {
            assert_eq!(run_entry(results, &[&[0x00, 0x0b]]), Err(RunError::Load(Error::Malformed)));
        }
        assert_eq!(run_entry(&[0x7f], &[&[0x0b]]), Err(RunError::Execution(Error::StackUnderflow)));
        assert_eq!(run_entry(&[0x7f], &[&[0x00, 0x0b]]), Err(RunError::Execution(Error::Trap)));
    }

    fn push_signed_const(body: &mut Vec<u8>, width: u8, value: i64) {
        if width == 32 && value == i32::MIN as i64 {
            body.extend_from_slice(&[0x41, 1, 0x41, 31, 0x74]); // 1 << 31
        } else if width == 64 && value == i64::MIN {
            body.extend_from_slice(&[0x42, 1, 0x42, 63, 0x86]); // 1 << 63
        } else if value < 0 {
            let const_op = if width == 32 { 0x41 } else { 0x42 };
            let sub_op = if width == 32 { 0x6b } else { 0x7d };
            body.push(const_op);
            body.push(0);
            body.push(const_op);
            push_i64_leb(body, -value);
            body.push(sub_op);
        } else {
            body.push(if width == 32 { 0x41 } else { 0x42 });
            push_i64_leb(body, value);
        }
    }

    fn signed_constant_module(width: u8, value: i64) -> Vec<u8> {
        let (value_type, const_op) = match width {
            32 => (0x7f, 0x41),
            64 => (0x7e, 0x42),
            _ => panic!("unsupported test width"),
        };
        let mut module = b"\0asm\x01\0\0\0".to_vec();
        push_section(&mut module, 1, &[2, 0x60, 1, value_type, 0, 0x60, 0, 0]);
        push_section(
            &mut module,
            2,
            &[
                1, 3, b'e', b'n', b'v', 7, b'c', b'a', b'p', b't', b'u', b'r', b'e', 0, 0,
            ],
        );
        push_section(&mut module, 3, &[1, 1]);
        push_section(&mut module, 7, &[1, 3, b'r', b'u', b'n', 0, 1]);

        let mut body = vec![0, const_op]; // no locals; signed const
        push_i64_leb(&mut body, value);
        body.extend_from_slice(&[0x10, 0, 0x0b]); // call capture; end
        let mut code = Vec::new();
        push_u32_leb(&mut code, 1);
        push_u32_leb(&mut code, body.len() as u32);
        code.extend_from_slice(&body);
        push_section(&mut module, 10, &code);
        module
    }

    /// A valid MVP module computes one signed integer operation and passes the
    /// result to an imported capture function, so assertions observe execution.
    fn signed_arithmetic_module(width: u8, lhs: i64, rhs: i64, opcode: u8) -> Vec<u8> {
        let value_type = match width {
            32 => 0x7f,
            64 => 0x7e,
            _ => panic!("unsupported test width"),
        };
        let mut module = b"\0asm\x01\0\0\0".to_vec();

        let types = [2, 0x60, 1, value_type, 0, 0x60, 0, 0];
        push_section(&mut module, 1, &types);

        let imports = [
            1, 3, b'e', b'n', b'v', 7, b'c', b'a', b'p', b't', b'u', b'r', b'e', 0, 0,
        ];
        push_section(&mut module, 2, &imports);
        push_section(&mut module, 3, &[1, 1]);
        push_section(&mut module, 7, &[1, 3, b'r', b'u', b'n', 0, 1]);

        let mut body = Vec::new();
        body.push(0); // no locals
        push_signed_const(&mut body, width, lhs);
        push_signed_const(&mut body, width, rhs);
        body.push(opcode);
        body.extend_from_slice(&[0x10, 0, 0x0b]); // call capture; end

        let mut code = Vec::new();
        push_u32_leb(&mut code, 1);
        push_u32_leb(&mut code, body.len() as u32);
        code.extend_from_slice(&body);
        push_section(&mut module, 10, &code);
        module
    }

    fn run_signed_arithmetic(
        width: u8,
        lhs: i64,
        rhs: i64,
        opcode: u8,
    ) -> (Result<Execution, RunError>, Option<u64>) {
        let bytes = signed_arithmetic_module(width, lhs, rhs, opcode);
        let module = parse(&bytes).expect("valid signed arithmetic module parses");
        let mut vs = [0u64; 16];
        let mut mem = [];
        let mut captured = None;
        let result = run(&module, &bytes, &mut vs, &mut mem, |idx, args, _| {
            assert_eq!(idx, 0);
            captured = Some(args[0]);
            Ok(None)
        });
        (result, captured)
    }

    #[test]
    fn signed_leb_negative_constants_decode_through_valid_modules() {
        for (width, values) in [
            (32, vec![-7, -65, -129, -8192, i32::MIN as i64]),
            (64, vec![-7, -65, -129, -8192, -(1i64 << 55), i64::MIN]),
        ] {
            for value in values {
                let bytes = signed_constant_module(width, value);
                let module = parse(&bytes).expect("valid signed-constant module parses");
                let mut vs = [0u64; 16];
                let mut mem = [];
                let mut captured = None;
                let result = run(&module, &bytes, &mut vs, &mut mem, |idx, args, _| {
                    assert_eq!(idx, 0);
                    captured = Some(args[0]);
                    Ok(None)
                });
                assert!(result.is_ok());
                let expected = if width == 32 {
                    sext32(value as i32 as u32)
                } else {
                    value as u64
                };
                assert_eq!(captured, Some(expected), "width={width}, value={value}");
            }
        }
    }

    #[test]
    fn signed_division_traps_on_zero_and_unrepresentable_quotients() {
        for (width, min, div_s) in [(32, i32::MIN as i64, 0x6d), (64, i64::MIN, 0x7f)] {
            assert_eq!(
                run_signed_arithmetic(width, 1, 0, div_s),
                (Err(RunError::Execution(Error::Trap)), None)
            );
            assert_eq!(
                run_signed_arithmetic(width, min, -1, div_s),
                (Err(RunError::Execution(Error::Trap)), None)
            );
        }
    }

    #[test]
    fn signed_division_returns_truncated_quotients_through_import() {
        for (width, div_s, cases) in [
            (32, 0x6d, [(-7, 3, -2), (7, -3, -2), (-7, -3, 2)]),
            (64, 0x7f, [(-7, 3, -2), (7, -3, -2), (-7, -3, 2)]),
        ] {
            for (lhs, rhs, expected) in cases {
                let (result, captured) = run_signed_arithmetic(width, lhs, rhs, div_s);
                assert!(result.is_ok());
                let expected = if width == 32 {
                    sext32(expected as i32 as u32)
                } else {
                    expected as u64
                };
                assert_eq!(captured, Some(expected));
            }
        }
    }

    #[test]
    fn signed_remainder_min_over_negative_one_is_zero() {
        for (width, min, rem_s) in [(32, i32::MIN as i64, 0x6f), (64, i64::MIN, 0x81)] {
            let (result, captured) = run_signed_arithmetic(width, min, -1, rem_s);
            assert_eq!(result, Ok(Execution { instructions: 9, status: 0 }));
            assert_eq!(captured, Some(0));
        }
    }

    #[test]
    fn wasm_module_parses_and_runs() {
        let module = parse(&TEST_MODULE).expect("parse");
        assert_eq!(module.n_types, 2);
        assert_eq!(module.n_imports, 1);
        assert_eq!(module.n_funcs, 2);
        assert_eq!(module.n_exports, 1);
        assert_eq!(module.mem_pages_min, 1);
        assert_eq!(module.n_data, 1);
        assert_eq!(module.n_code, 1);

        let mut vs = [0u64; 256];
        let mut mem = [0u8; 65536];
        let mut out = [0u8; 16];
        let mut out_len = 0usize;
        let mut prints = 0u32;
        let n = run_io(&module, &TEST_MODULE, &mut vs, &mut mem, &[0; shared::startup::SIZE], &[], no_vfs, |byte| {
            out[out_len] = byte;
            out_len += 1;
            prints += 1;
        })
        .expect("run");
        assert_eq!(n, Execution { instructions: 74, status: 0 });
        assert_eq!(&out[..6], b"WASM42");
        assert_eq!(prints, 6);
        assert_eq!(out_len, 6);
    }

    #[test]
    fn rejects_bad_magic_and_version() {
        let mut bad = TEST_MODULE;
        bad[0] = 0x7F;
        assert_eq!(parse(&bad), Err(Error::BadMagic(0x6D73_617F)));
        let mut badver = TEST_MODULE;
        badver[4] = 2;
        assert_eq!(parse(&badver), Err(Error::BadVersion(2)));
    }

    #[test]
    fn rejects_unknown_opcode_and_truncation() {
        let mut bad = TEST_MODULE;
        // 首条 i32.const 0（code 段 body 首指令，偏移 57）换成 0xFF
        bad[58] = 0xFF;
        let module = parse(&bad).expect("parse still ok");
        let mut vs = [0u64; 256];
        let mut mem = [0u8; 65536];
        let err = run(&module, &bad, &mut vs, &mut mem, |_, _, _| Ok(None)).unwrap_err();
        assert_eq!(err, RunError::Execution(Error::UnknownOpcode(0xFF, 58)));
        // 截断模块 = 结构非法
        assert_eq!(parse(&TEST_MODULE[..100]), Err(Error::Malformed));
    }

    #[test]
    fn rejects_mem_too_small_and_empty_module() {
        // 线性内存小于声明页数 → MemOob（页数检查先于数据段实例化）
        let module = parse(&TEST_MODULE).expect("parse still ok");
        let mut vs = [0u64; 256];
        let mut mem = [0u8; 128];
        let err = run(&module, &TEST_MODULE, &mut vs, &mut mem, |_, _, _| Ok(None)).unwrap_err();
        assert_eq!(err, RunError::Load(Error::MemOob(65536)));
        // 空模块（仅 header）= 无导出入口
        let mut vs = [0u64; 256];
        let mut mem = [0u8; 65536];
        let empty: [u8; 8] = [0x00, 0x61, 0x73, 0x6D, 0x01, 0x00, 0x00, 0x00];
        let module = parse(&empty).expect("header-only parse ok");
        assert_eq!(
            run(&module, &empty, &mut vs, &mut mem, |_, _, _| Ok(None)).unwrap_err(),
            RunError::Load(Error::NoEntryPoint)
        );
    }

    #[test]
    fn if_else_typed_block_and_conversion_opcodes_execute_accurately() {
        // Test:
        //   if (result i32) [cond=0] -> else branch pushes 0x1234 -> i32.store16 @0
        //   i32.load16_u @0 -> i64.extend_i32_u -> i64.const 1<<33 -> i64.or -> i32.wrap_i64
        //   returns 0x1234 (4660).
        let mut bytes = b"\0asm\x01\0\0\0".to_vec();
        push_section(&mut bytes, 1, &[1, 0x60, 0, 1, 0x7F]);
        push_section(&mut bytes, 3, &[1, 0]);
        push_section(&mut bytes, 5, &[1, 0, 1]);
        push_section(&mut bytes, 7, b"\x01\x06_start\0\0");
        let mut body = vec![0]; // 0 locals
        body.extend_from_slice(&[
            0x41, 0,          // i32.const 0 (store addr)
            0x41, 0,          // cond = 0
            0x04, 0x7F,       // if (result i32)
            0x41, 0x2A,       //   42 (skipped)
            0x05,             // else
        ]);
        body.push(0x41);
        push_i64_leb(&mut body, 0x1234);
        body.extend_from_slice(&[
            0x0B,             // end if
            0x3B, 1, 0,       // i32.store16 align=1 off=0
            0x41, 0,          // addr 0
            0x2F, 1, 0,       // i32.load16_u -> 0x1234
            0xAD,             // i64.extend_i32_u
            0x42,
        ]);
        push_i64_leb(&mut body, 1i64 << 33);
        body.extend_from_slice(&[
            0x84,             // i64.or
            0xA7,             // i32.wrap_i64 -> 0x1234
            0x0B,             // end func
        ]);
        let mut code = vec![1];
        push_u32_leb(&mut code, body.len() as u32);
        code.extend_from_slice(&body);
        push_section(&mut bytes, 10, &code);

        let module = parse(&bytes).unwrap();
        let mut vs = [0u64; 32];
        let mut mem = vec![0u8; 65536];
        let exec = run(&module, &bytes, &mut vs, &mut mem, |_, _, _| Ok(None)).unwrap();
        assert_eq!(exec.status, 0x1234);
        assert_eq!(&mem[..2], &0x1234u16.to_le_bytes());
    }
}
