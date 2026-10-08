## 1. 固定与校正

- [x] 1.1 核原首次进入 owner、G-stage activation、MP fence、entry/trap assembly 和 D126；只校正原 ABI 段落的 fence 顺序与 HS SPIE。

## 2. 验证与交付

- [x] 2.1 核限定 diff、全部本地链接与 OpenSpec strict，保留验收边界及固定输入；独立 commit/push 后继续原 F1/F2。见[证据](evidence/20261008-entry-contract.md)，实际验证记录位于 `/tmp/scriptos-root-bootstrap-contract-delivery-20261008-v1`。
- [x] 2.2 按独立 review 精确说明 SPP 的位编码为 1，首次 VS 返回由既有 hstatus.SPV 配合确定；限定文档补正，不改首次或运行期 CSR 实现。限定 diff、链接和 strict 再核，补正收据位于 `/tmp/scriptos-root-bootstrap-contract-delivery-20261008-v2`。
