# Native 符号与加载 recipe 实现落点

只读索引，未运行 Cargo/QEMU。测试名和行号仅用于定位现有证据，不据此推断覆盖完备性。

- checkout HEAD：`f5bb246d315e108e68e552dcab0680ec1566836f`
- checkout 有未跟踪的本地配置目录；本清单未修改 tracked 文件。
- 输入文档 SHA-256：
  - `docs/interfaces/storage-formats/native-symbol-requirements-v1.0.md`: `087cdeba32fdd37512a4521982409d05fd8cca5c70c35c0f6d53e0b2ce29b765`
  - `docs/interfaces/storage-formats/native-load-recipe-v1.0.md`: `36447cfa79eeab567193a2a061cbe370b079c3da0cbbed9e9db5a2543194fd42`

## 代码位置

`crates/packaging/src/lib.rs:36-39` 从 `package_native_core` 重导出 `native_dynamic`、`native_elf`、`native_load`。公共核心物理源文件是 `crates/package-native-core/src/native_elf.rs`、`native_dynamic.rs`、`native_load.rs`；测试位于 `crates/packaging/tests/`。这里记录的是模块物理位置，不代表缺陷。

## 符号需求文档 → 实现与测试定位

| 文档要求 | 实现入口 | 现有测试定位 |
|---|---|---|
| RV64 header、只读 program-header notes，强制 ABI 与 imports notes、拒绝未知/重复/缺失 note；同一 ELF bytes 上再解析动态符号并匹配 imports note | `native_elf.rs:159-167` `NativeElfDeclarations::check_dynamic_symbols`；`:169-263` `parse`；`:350+` `rv64_header`。动态部分由 `native_dynamic.rs:123-160` `DynamicSymbols::parse` 开始 | `native_notes.rs:49` `linked_rv64_notes_survive_removal_of_all_section_headers`；`:70` `header_and_program_header_fail_closed`；`:113` `note_segment_bounds_padding_owner_and_required_set_are_checked` |
| 唯一 file-backed PT_LOAD 映射、PT_DYNAMIC 上限/终止、DT_NEEDED 顺序与唯一性、DT_HASH/nchain、DT_SYMENT及symbol[0]、版本链与有界字符串表 | `native_dynamic.rs:68-88` `Image::at`；`:123-160` 主 parser/动态表；`:160-211` tag、DT_NULL、NEEDED；`:212-275` HASH/symbol table/version ranges；`:499+` `read_versions` | `native_dynamic.rs:92` `real_multi_imports_accept_both_grouped_and_interleaved_version_records`；`:107` `version_record_headers_and_aux_ranges_fail_closed`；`:240` `malformed_dynamic_addresses_counts_and_aliases_are_rejected`；`:290` `version_chains_hashes_flags_and_undefined_kinds_fail_closed`；`:399` `truncation_cannot_hide_required_file_backed_data` |
| Undefined/defined 符号的 binding、visibility、kind、size、version及ordinal约束；拒绝重复键 | `native_dynamic.rs:276-361` imports/exports解析与排序/重复检查；`:403-422` `check_provider_symbols`；`:424-446` `check_import_contract` | `native_dynamic.rs:131` `actual_versioned_import_matches_two_explicit_providers_after_strip`；`:290` `version_chains_hashes_flags_and_undefined_kinds_fail_closed`；`:335` `type_size_visibility_and_exact_version_are_separate_constraints` |
| canonical per-slot projection与domain-separated BLAKE3；imports-note计数和摘要相符；direct provider显式选择 | `native_dynamic.rs:364-388` `requirement_digest`；`:390-401` `check_imports_note`；`:403-422` direct-provider symbol comparison | `native_dynamic.rs:185` `independent_projection_and_note_digest_bind_real_symbols`；`:131` `actual_versioned_import_matches_two_explicit_providers_after_strip` |

文档也明确限定该层不验证完整 ABI contract 内容、relocations、目标语义或 provenance；符号匹配不代签包身份、policy或完整准入。见 `native-symbol-requirements-v1.0.md` 开头与“证据与剩余门”段。

## Load recipe 文档 → 实现与测试定位

| 文档要求 | 实现入口 | 现有测试定位 |
|---|---|---|
| PT_LOAD排序/边界/页权限、PIE entry、GNU_STACK、GNU_RELRO与允许的辅助program headers | `native_load.rs:126-208` `NativeLoadRecipe::parse` 的program-header扫描；`:209-328` RELRO/entry及动态表处理；`:58-123` 访问器和 `final_page_flags` | `native_load.rs:59` `real_relocations_bss_and_final_permissions_survive_section_removal`；`:151` `segment_permissions_geometry_entry_and_relro_fail_closed` |
| Dynamic tag allowlist与eager binding；RELA/JMPREL配对、长度、上限、范围及RELACOUNT规则 | `native_load.rs:126-130` 调用 `check_tags`；`:533-569` `check_tags`；`:126-328` RELA/PLT表与relocation读取 | `native_load.rs:190` `relocation_tables_symbols_addends_and_targets_fail_closed`；`:239` `every_required_file_backed_prefix_is_rejected` |
| R_RISCV_64、RELATIVE、JUMP_SLOT类型/符号/addend/目标范围，拒绝重复目标；按原dynsym index和NEEDED ordinal绑定直接provider | `native_load.rs:210-428` table、目标、definition、symbol检查；`:433-475` `relocation_bindings` | `native_load.rs:59` `real_relocations_bss_and_final_permissions_survive_section_removal`；`:190` `relocation_tables_symbols_addends_and_targets_fail_closed`；`:257` `relative_can_initialize_bss_and_represent_a_one_past_pointer` |
| 校验完成后才写宿主输出；容量、placement、provider、所有重定位值先检查；BSS/padding清零且尾部保留 | `native_load.rs:480-530` `materialize` | `native_load.rs:109` `materialization_failures_never_touch_destination`；`:59` `real_relocations_bss_and_final_permissions_survive_section_removal` |
| 符号需求与notes/manifest/content ABI联合自检（仍是内容一致性，不是执行准入） | `native_elf.rs:48-114` `check_package_contents`；`:159-167` same-object symbol+imports note；`native_load.rs:58-123` export contract/final requested page flags | 本任务涉及的直接测试索引见 `native_notes.rs` 与 `native_dynamic.rs` 行号；recipe行为见上表 `native_load.rs` 测试。 |

recipe 文档声明输出是宿主字节模板、没有持久化 wire/完整 LoadPlan/MM 安装或封页事实。后续 source-bound 普通 Native host plan 的入口是 `crates/packaging/src/native_load_plan.rs:60-162` `NativeLoadPlan::check`：从 checked deployment 读取选定代码成员、解析声明与recipe、由imports note slot关联checked edge，并生成相对重定位绑定。文件自身注释也称其为 unsealed host plan（`:1-3`、`:177-179`）。这不是 C5 Native runtime execution 证据。

## 测试索引

- 动态符号：`crates/packaging/tests/native_dynamic.rs:92-411`，包括真实多版本符号/显式provider、projection+note digest，以及结构/版本/类型/可见性/截断负例（精确名称见上表）。
- ELF notes：`crates/packaging/tests/native_notes.rs:49-216`，包括 section-header removal、header/program-header、note边界/所有者/必需集合及manifest/declaration关联（精确名称见上表）。
- 加载recipe：`crates/packaging/tests/native_load.rs:59-270`，包括真实relocation materialize、失败不改destination、segment/entry/RELRO、relocation以及file-backed-prefix负例（精确名称见上表）。

以上只把文档条款映射至源码函数和测试入口。未根据测试名称推断代码路径一定执行、全部边界均覆盖或普通 Native 已在目标运行时成功。
