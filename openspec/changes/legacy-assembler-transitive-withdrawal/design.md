# Design: 用原有限表关闭依赖闭包

当前循环只比较`b.provider == name`。直接依赖者停用时，其p键也被注销，但以该依赖者为provider的下一层未进入匹配条件。应由原条目表在撤出中覆盖全部受影响consumer，保持依赖者先撤、provider后回收，不建立第二张长期图或新的调度服务。

MAX_ENTRIES=4保证局部扫描可有界；实施需重新核环、共享consumer和幂等停用，避免循环或重复注销。与从零装配比较活跃键及绑定有效性；inactive与cold-failed的历史记录无需假称逐字段相等。宿主核心观察不代签真实IPC撤出、进程stop或formal all-hart drain。
