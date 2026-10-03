# 普通 SYSTEM MM 请求审计证据

基线 `277731d4afc15872a4e798809cbfee8bfc568925`。对应[18项逐项报告](../../20261003-mm-system-runtime.md)与[单次 bulk profile 发布提案](../../../../bulk-profile-single-publication/proposal.md)。这是限定范围的历史主机证据。

`runs/` 保留67份原始文件：11条实际命令及UTC/RC、stdout/stderr、初版与更正摘要、三版test-only补丁和输入SHA。stderr仅以固定mtime的gzip保存；`original-copy-map.json`同时记录原字节及保存字节SHA。早期 `files.txt` 只是当时清单，完整文件集以最终manifest为准。

`actual-tests.json`由root独立读原stdout及物理测试声明：01–04共15项唯一既有正确性测试通过；05/06为零选；07/08为新增观察代码的 `println!` 宏路径编译错误；09实际选中但第二次placement被原4页额度拒绝；10/11各选中并完成一项错误现状观察。这两项观察不计入正确性测试，也不代表修复完成。摘要解析错误及其修正另见 `derived-metadata-correction.json` 和保留的初版文件。

三版补丁均只向既有test module新增观察。v1用未限定宏，v2改为 `std::println!`；v3只把MM测试的合法owner virtual ceiling从4改为7并重算canonical transfer digest。root逐版从Git基线重建并核对输入SHA；最终两份观察源压缩保存在 `final-observation-sources/`。它们未进入生产源文件。

MM观察使用合成Buffer raw handle，证明的是原registry admission。kernel观察沿用既有三根production-shape host图及测试Resident/device gateway：关闭首次发布时的临时descriptor腾出槽位，保持原sealed profile/owner mapping，以第二个request和合法provider reservation/GVA发布另一个Buffer，grant deadline为1150和1155。两夹具相互独立，没有证明真实十一根C4 MM Receive/Reply、guest PTE/HS、硬件DMA或普通用户可达。

`baseline-inputs.json`固定24份审阅输入的Git blob/SHA；`source-slices.json`将关键契约和实现片段绑定到该基线。并行M1/D132文档的工作区变化保留于 `concurrent-work-preserved.json`，不混入本轮提交。`cleanup.json`记录两个本轮专属Cargo target的实际清理，共1820068KiB；归档工具因pinned task/workspace保护拒绝归档，工作树保留，补丁和源文件已保存。结果见 `worktree-archive.json`。

`delivery/`保存两项严格OpenSpec验证、18行/4个未实施任务及相对链接检查。`manifest.json`精确列出除自身外的文件集和SHA；`verify-evidence.py`只读复核证据、原命令结果、Git基线、补丁重建、源声明及交付范围，不运行Cargo或修改文件：

```sh
python3 openspec/changes/poc-to-target-cutover/reviews/evidence/mm-system-runtime-20261003/verify-evidence.py
```
