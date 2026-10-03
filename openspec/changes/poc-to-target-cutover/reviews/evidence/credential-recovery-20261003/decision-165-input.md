## 165. Credential双窗口的boot/MM准入（2026-09-10）

沿§158–160/164的原工件接线。Credential读出的记录会含credential payload，所以原raw读取页
保持SystemSecret；Identity返回公开恢复记录，其响应页继续Ordinary，也继续复用为公开
descriptor暂存。两项均为一页RW/NX、WriteTransferred，原key 1/slot 2到raw、key 2/slot 4到
Identity。没有新增页、Buffer类型、操作或运行期profile。Credential仍只直接依赖Entropy(6)
和Identity(8)，raw(5)是Identity的祖先；为了允许这个Endpoint再加一条直接依赖没有必要。

完整producer和boot共用一份Credential布局检查：24页Secret state、Secret raw页、Ordinary
Identity页、Secret stack，其它mapping只能Ordinary且不可写。state从唯一额外Secret private
mapping识别，不能用Entry/startup/TLS/env或窗口别名替代。普通代码与启动段仍合法。
boot从root index或Entry选择专门门，空/部分/额外profile也必须拒绝；完整两项selector、
mode、页数、预算/deadline、两个client的来源/interface/revision/rights/depth/queue全等。
raw queue原值4移到shared由machine引用，不改变已冻结七根profile的数值。

MM沿原Active sealed binding、complete-set digest/count、当前owner mapping和provider route
重验。Credential root 9/role 10/Entry与6|8依赖必须一起匹配；raw profile只接raw Entry，
Identity profile只接Identity Entry，接口revision/opset和live provider Process也一起检查。
raw复用原Secret派生，Identity复用原Ordinary派生；两者底层memory仍Private，独占转交
由Buffer custody表达。class对调不能退回generic分支。原外层的resident/source lease、
Endpoint generation、StartFact、PTE发布和terminal归还检查继续复用；不增加回收旁路。
Credential Ready保持v2，原摘要已经绑定这两类窗口和公开descriptor用途，无需为了新增
校验再造协议版本。raw的role/domain/operation授权仍在原Receive入口先执行；当前四domain
尚未激活，不能用本轮局部准入证明真实服务已运行。

验证：packaging/shared/system-services全量810项通过，5项真实ELF检查默认ignored；kernel
全939项通过。新增boot与MM测试覆盖两profile正例、错class/额外可写、空/部分集合、预算、
角色/Entry/依赖和两种provider路由漂移。boot负例先通过通用plan/handle parser再验证联合门
拒绝；MM私有binding fixture只表示完整集合激活后的输入，不声称signed generation。

真实Credential Native重新构建并经过完整producer：ELF 101792 bytes、plan 576 bytes、image
73728 bytes，state/raw/Identity mapping indices为[2,3,4]，测试工件stack为512KiB。PackageRevision
为7fb4537174f1e2b07ebb16a3c3d980dead22f041e802c3653c6d89582ea64807。使用测试provenance，
不替代完整builder roster和十一根signed/QEMU证明。RV64 formal-c3 check通过。

正式Native内核及原formal runner完整call-depth段通过：45个runtime ROOT最大231328/245760
bytes，bootstrap仍60816/65536。Thread/idle当前256KiB（runtime 240KiB+entry 16KiB）够用，
本轮没有压缩单帧；后续实际需要可以扩大。§164尚未闭合的raw服务间接跳转/各root实际栈
分配仍交5.6，不能把这次内核栈门当作服务调用图证明。

日志保存在target/credential-secret-前缀的full、kernel-full、native、real-elf、kernel-check、
formal-native、stack.log与stack/目录。OpenSpec strict、目标rustfmt和diff检查通过。四domain/
staging、Package/assembler真实服务、十一根联合producer与signed/QEMU及故障回收继续；
5.2/5.4/5.6/5.7仍开放。未归属的native_code_closure_corpus修改保持原样、不纳入提交。

