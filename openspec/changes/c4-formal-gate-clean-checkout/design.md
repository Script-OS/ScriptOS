## Context

正式 Native 调用图先提取 ELF 边，再注入经源码指纹固定的 sort 递归上界，最后运行原 call-depth walker。补充工具属于门禁的必需依赖，不能因它位于某个 agent 的未追踪工作目录而获得交付保证。

## Goals / Non-Goals

**Goals:** 干净检出包含全部证明工具，拒绝 corpus 与当前真实输入证明均可重复。

**Non-Goals:** 不替换 walker、不放宽预算、不重写排序算法、不清理其它 agent 配置目录。

## Decisions

复用当前两份工具，不新增证明实体。先审查 symbol 分类、递归界和指纹闭包，再记录现有文件；在隔离检出中验证缺文件问题已消除。必须证明 source drift、未知 sort 类型及非法递归继续失败。

## Risks / Trade-offs

工具链源码指纹故意严格；升级工具链需另行复核，不能删除指纹使门变绿。完整正式门需 signing key，核验只能消费既有授权输入，不读取或记录密钥内容。
