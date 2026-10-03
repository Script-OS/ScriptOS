## 1. 原 MM Pinned DMA 受理（PROPOSED；未实施）

- [ ] 1.1 核定原root/profile有界请求事实、Process高水位及未决/终态寿命，固定跨operation key规则，保留device Release语义。
- [ ] 1.2 在op5前受理并绑定DMA请求；结构化拒绝较低未受理、跨operation同key和字段漂移，提交新成功高水位并保留ambiguous恢复，不新增virtual reservation或重复charge。
- [ ] 1.3 加入跨操作序号、等值原对象/grant恢复、换profile、失败/超时/容量/终态及不同caller回归；当前错误观察替换为拒绝/状态不变验收。
- [ ] 1.4 完成限定MM/原kernel DMA组合回归、适用正式构建/栈/容量和OpenSpec范围检查；完整用户启动、普通D90及动态DMA另行验收。
