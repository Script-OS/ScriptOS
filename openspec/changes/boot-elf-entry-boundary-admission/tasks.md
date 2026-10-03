## 1. 原 policy 内修复（PROPOSED；未实施）

- [ ] 1.1 逐值对照producer、formal入口汇编和Rust live复核的同一linker边界。
- [ ] 1.2 在原formal bounds检查完整对齐/range条件，保留现有relocation与empty-table语义。
- [ ] 1.3 将当前入口已有8-byte边界条件同步到权威offline接口，保持revision与proof/wire不变。
- [ ] 1.4 回归四种错误边界、aligned shift和原合法/错误corpus，核真实最终ELF并清理独占缓存。
- [ ] 1.5 回填strict与实际正式门证据；不放宽入口，也不代签普通root或C5用户执行。
