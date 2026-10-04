# 同一组 linker 边界

`validate_formal_bounds` 已持有唯一section与exact local-hidden symbols，直接在这个owner内对照 `formal_entry.S` 和 `validate_live_relocations` 所需条件。不重新分配符号、扩大允许relocation type或另设validator。RELA两个端点都8-byte aligned且长度24-byte整倍数；GOT/data两个端点也8-byte aligned。image bounds继续zero start与完整normalized load end。

对齐只是必要条件；保持各section的file/VA affine loadability、target完整范围、strict offset order、actual-image addend及GOT[0]排除。empty RELA的start=end仍需对齐，不形成另一入口。原合法aligned table移位作为正对照；四种准入漏洞与长度不足target作为独立负对照。

同步boot-bundle/kernel-bootstrap权威规则中的offline条件，不以修改汇编放宽当前fail-closed门。实现和限定证据见[evidence/results.md](evidence/results.md)；真实最终ELF已用当前producer重验，但正式nightly重建、guest启动与完整BOOT门仍由后续apply负责。
