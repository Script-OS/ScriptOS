# F1 5.4 current Native major 文档同步

基线 `2584855d7fa5e67aa27b8644cea40e5a57d29a97`。四个候选文档编辑前均与该
parent blob逐字一致；未包含并行未提交文档修改。

独立review固定95后确认 native-notes当前字段11、RootImage offline producer当前11、
memory-service当前11与interfaces入口12都落后于shared current exact13。
只读census SHA256 `6b090b581d02378fcd82eada7693e8af55ce6f0bdbe621c594e7fc2d0280a030`。

本片只同步这四处当前说明到exact13/v13.0。Native note schema1及256-byte布局、
RootImagePlan字段与独立Trap1/Startup2/Loader1保持；memory-service仍引用v11.1定义的
FaultEnvelope2，经v12和v13继承，未改变FaultReply key或扩大原未验收边界。

Boot bundle开头2026-08-30 checkpoint（当时KABI5）、v11.1/v12/v13历史规范及F1
identity/ProcessSelf回执保留。只改当前文档引用，不构建、增加测试或改运行期。
F1 2.1、F5 3.1与完整M1仍开放。

验收：共享常量和ABI v13规范均为exact13，四个新current链接均指向该规范；历史
checkpoint和历史规范/回执逐字对照、限定diff、OpenSpec strict通过。receipt在
`/tmp/scriptos-f1-current-major-doc-check-20261007.json`，不将临时路径当运行期来源。

独立check receipt SHA256 `ee7eebfff31e04333d3d55fdd0bcc68ae8e1b2c13ed215cae110c18d2cfbdda4`。
