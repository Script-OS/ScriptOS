# 债务计数修复独立复验收据

固定实现 `cd05cdaee5262ced19ebe65901b42324689acee9`，checker完整输入SHA为`45f76a84bbbc39ede87014d61bba02a5bb64d2b3f75ca2d93d2ed6ffc54c2365`，baseline保持`1aab9ca4d69e77699e1591eb212fec333e38aca3dbec49f3bd82842dd89a4fb9`。Root冻结完整脚本/baseline、逐字核候选Git后在临时副本执行，不修改生产扫描输入。

[manifest.json](manifest.json) 列归档及每成员SHA/尺寸；[inputs-and-results.tar.gz](inputs-and-results.tar.gz) 内 independent/manifest.json 保存36次实际argv/cwd/PATH/fixture/预期/实际RC，逐案stdout/stderr与12类条件的输入/shim完整保留。最终probe.rs是最后一案，重放每案应使用该案fixture_content；shim路径及cwd在自己的临时目录重建，不依赖原scratch路径。一个初始静态预检误要求字面test命令，实际代码使用`[`，在0个checker执行前RC1终止；初始记录保留，后续36次不是隐去失败后推算的通过。

current-before-count-fix/为Root交接前在98e34101实际default/details两次RC1；current-after-count-fix/为Root在c572c3f4实际default/details两次RC1，455 eligible文件哈希前后保持。两轮都仍拒绝808/800与624/610；完整details保留。owner/是实施agent的15-case与真实门收据复制件，明确不是Root新增执行；published/是实际已发布7路径patch（含其误纳入的Root B1 plan段，B1报告/证据已由c572c3f4补齐），不声称该提交只含checker。task-state/冻结其时profile/legacy block/B1未完成清单。

本组独立验证实际36次fixture、4次真实门，且所有正反结果符合预期。归档完整保存输入和输出；未运行Rust、formal verifier、签名或QEMU，不生成Cargo产物，不能代签正式profile、登录/shell/app-deps。原8次缺陷复现仍在新change自己的原始归档，不重写为这次修后结果。

[只读QA](report-qa.json) 核103个成员、36条实际调用和4条真实门、455路径输入及已发布Git字节；两项OpenSpec strict、191个本地链接和Root限定diff/尾空白检查通过。QA不增加checker执行数。
