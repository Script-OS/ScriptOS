# 架构债务观测范围对账

## Why

P0-C的`pid_message_ipc`声称观测“PID/Message作为路由、身份或服务发现”，实际对全部eligible源码使用`*_PID`/`Message`文本匹配。冻结初始4315d58e与当前源码后，真实原门得到812→847、净增35；`crates/boot/run.sh`增加25条宿主QEMU/timer/tail等子进程PID使用，两条正式服务注释明确声明不继承legacy PID/Message，也被计入该类。它们不建立guest PID路由或Message协议。`raw_hpa_gpa`同样把现代HiveBase coherent mapping的解释注释计为裸地址契约，而原C7清单明确保留kernel/HiveBase私有物理地址管理。

这使文本变化被当成架构回退，并会污染C6/C7的删除/替代观测；不等于所有新增行都无真实债务。精确来源、原命中和限制见[本轮审计](../poc-to-target-cutover/reviews/20261005-architecture-debt-gate.md)。当前847/819、626/610仍是原规则下真实RC1，不能直接称门已通过。

## What Changes

先按既有类别的职责核对完整命中与C7保留/删除边界，再在原checker内限定这些已确认误分类的观测：宿主子进程生命周期不是guest PID路由；否定旧协议的说明不是消费者；合法私有physical mapping说明不自证裸地址跨边界authority。保留真实legacy定义、wrapper、consumer、loader和混合文件中的实际旧路径，不整目录屏蔽harness或kernel/HiveBase。

同一修正规则必须同时投影初始输入和当前输入，记录每条排除依据及前后计数；沿原baseline只下调的纪律，不提高额度、不删除/改名被审计源码规避、不承诺本项目使正式门全绿。单独的扫描错误传播由其[原项目](../architecture-debt-scan-error-propagation/proposal.md)负责。

本项 **已实施**。不新增运行时实体、AST服务或另一份债务权威账本。

## Capabilities

`skip_specs: true`；对齐P0-C与C6/C7原债务分类/覆盖映射，不改变OS runtime、权限、wire或C5 apply。

## Impact

限于原checker的相关观测规则、依据4315d58e原输入将PID/Message baseline从819下调至800、外部宿主验证与本项证据。raw HPA/GPA baseline保持610。完整profile同步、真正legacy债务退役、普通登录/shell/app-deps继续独立实施。
