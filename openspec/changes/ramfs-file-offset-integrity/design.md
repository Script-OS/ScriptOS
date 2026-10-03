## Context

RamFs内部helper的u32::MAX表示旧append，0表示旧整内容替换。FileOps却接受u64，未经检查的截断把一个不同位置的请求转换成有效小偏移或append。目标RV64与本轮aarch64 host均为64位，此问题不是usize平台宽度推断。

## Goals / Non-Goals

保证公开FileOps使用调用方完整offset，所有不可表示的offset+length明确失败，失败不产生写入。最小实现不新增manager/协议/error，不改变FAT、inode生命周期或整个truncate/append API；正式服务的操作schema仍属于C5。

## Decisions

1. 检查前不把offset缩窄到u32；使用checked加法和既有arena/output边界，只有完全合法后才转索引。不能仅检查截断后的值或把saturating计算当作准入证明。
2. FileOps的整数offset不是append选择。`u32::MAX`/`u64::MAX`在该入口不得命中helper sentinel；旧service的显式内部append可保留在其调用边界，不能成为formal兼容路径。
3. 越界失败沿原VfsError返回且不改内容/长度/mtime。空write与offset==0的现有行为须单独写清，避免在本项暗含POSIX全量兼容或正式truncate需求。
4. 回归覆盖普通偏移、arena边界、u32最大值、2^32、2^32+1、u64最大值及offset+length溢出，逐项断言实际bytes/length/mtime；独立观察中的Ok是错误现状，不是目标通过。

## Risks / Trade-offs

helper还由旧service直接调用，修正FileOps时须复核它的明确append调用，避免将一个内部操作静默改成另一个操作。无需扩容、分配4GiB内存或使用真实磁盘重现该问题；host观察保持8KiB实例即足够。
