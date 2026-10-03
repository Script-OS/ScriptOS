# MM Pinned DMA 请求身份证据

基线 `4e3a66f2c0854a0e429d8b3a39e296ee884228a3`。对应[12项审计](../../20261003-mm-request-identity.md)和[限定提案](../../../../mm-pinned-dma-request-identity/proposal.md)。

`runs/`保留01–04全部命令metadata与原输出：01/02实际13项既有host tests通过；03因新test未限定`MmSystemMemoryRequest`而编译失败，stdout为空、未启动测试；04限定类型后实际执行1项观察，输出DMA id1/2/3三个case。04派生marker错误保留初版和更正，不以摘要替代raw结果。stderr仅gzip保存，`original-copy-map.json`核对原字节及保存字节SHA。

`actual-tests.json`由root从原stdout和物理声明独立导出。观察在device request2已提交后，执行原authorization、canonical decode、target解析并观察water仍为2；它没有执行Native MM adapter/op5。原kernel三根production-shape fixture独立执行过device id1→DMA id1并核source/grant恢复。两条路径没有串成实际十一根C4或硬件运行，也未证明重复pin或普通用户可达。

复用工作树的HEAD为`277731d4...`；本轮和该HEAD之间只有审计文档变更，选定production source/lock与本轮基线相等。上一轮bulk观察保留但此次全部过滤。两版MM test-only补丁与最终观察源码保存；观察代码不能作为修正验收。`baseline-inputs.json`绑定选定Git输入，`manifest.json`绑定完整证据文件集。`cleanup.json`记录两个本轮专属Cargo target清理；工作树沿已记录的pinned保护继续保留。

`delivery/`保存两项strict校验、12行/4个未实施task/相对链接及范围检查。只读核验命令不运行Cargo或修改文件：

```sh
python3 openspec/changes/poc-to-target-cutover/reviews/evidence/mm-request-identity-20261003/verify-evidence.py
```
