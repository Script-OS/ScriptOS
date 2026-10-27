# ScriptOS Native kernel ABI v35.0

Native revision **35** 硬切；未改条款继承 [v34.0](native-abi-v34.0.md)。Environment v2 不保留兼容 decoder。

## 当前 Environment Session 引用

Environment interface revision **3**，operation-set `0x534f53454e560003`。原 SESSION1、COMMIT_BASE2、CREATE_VIEW3、READ_VIEW4、CAPTURE_VIEW5 保留编号，增加 OPEN_SESSION6、SHARE_SESSION7。Session 与 View 复用原 ServiceReference（tag22），没有新 arena。

| 引用 | interface | rights | 实际来源 |
|---|---|---|---|
| Session | `[0x534f53454e565345,1]` | READ1、COMMIT2、MUTATE4 | 当前 provider 原单 Session 的 key、UserScope、完整 Received controller |
| View | 原 immutable EnvView interface | READ1 | 原 Raw immutable EnvBlock object |

OPEN_SESSION 返回真实 Session7 引用；同一原 Session 只允许实际原 controller 重开，不按 UserId 允许其他进程接管。SESSION 的 Set/Unset/Reload/Logout 必须 Borrow MUTATE4，CREATE_VIEW 必须 READ1，COMMIT_BASE 必须 COMMIT2。Kernel Resolve 除 subtype、rights、当前 UserScope 与期限，还验证 provider 的 sealed CallerSource；provider 再核原 Session key。Logout、失效和重开使旧 key 失效。

SHARE_SESSION 必须持有 READ|COMMIT3，以原 conditional Mint 在同 Kernel gate 检查真实父引用仍活着，返回仅 READ|COMMIT3 的子引用。普通 `env` 不能修改或结束 Shell Session。View 的 readonly facts 不能成为 Session 授权；CAPTURE_VIEW 只接受真实 BootRoot 启动调用。

## VFS cwd 与 ResolutionRoot

VFS Endpoint、Directory 和 File interface 均硬切至 revision **2**，operation-set 为 `0x534f535646530002`；原 Entry、十二个 operation 和附件数量不变。Directory facts 分别保留当前 `file` 与原 `root`，打开子目录不会重设 ResolutionRoot。相对路径从实际 cwd 开始，绝对路径与绝对 symlink 从原 root 开始，`..` 由 provider 按当前 Head 解析并限制在该 root 内；父目录查找复用原 resolution budget。

Shell 将 `cd` 的原路径交给真实 VFS，保留 symlink 与 `..` 的先后语义。当前 `/data` 入口由实际 UserScope root 授权；其他根需要对应后端能力，不能改写成 `/data` 下的同名路径。

## 原 Namespace 与普通 Action 启动

Namespace UserLaunch 保持原六附件：Namespace Borrow、immutable body Borrow、三个 stdio Move、一个 context Move。File Action 的 context 是实际 Directory 引用；`env` 的 context 是上述实际 Session3 引用。实际 Catalog target、Entry 和完整 Source checker 决定 context 的用途，字符串不授予权限。

`SOS.ENVACT.v1!!!` 是 NoEnvironment 普通 Native Entry，九个真实初始槽为 `[0,1,2,3,4,5,7,8,9]`：0 ProcessSelf、1 Namespace、2 Clock、3 stdin、4 stdout、5 stderr、7 Environment client、8 MM client、9 Session3。没有 VFS grant。原 MM profile2 只为 endpoint7 绑定一个 linker 自有 4KiB Ordinary RW 页，无 heap。原 PM phase19 在核 exact Entry/initial specs 后复用同形八个 Move 附件；CoreInitialPlan 仍为 revision4、最多七个 extras。

Shell 从自己持有的实际 Session 分享引用，`env` 创建并读取 immutable View，`env commit` 提交同一 Session 当前 canonical merged map。原 Raw Head CAS 与历史记录仍是唯一持久提交 owner：新 operation 必须匹配当前 Session captured base 与 merged map；相同 origin/id/expected/map 的历史重放返回原 receipt，不重复 CAS，也不清除之后的 export。成功新提交推进同一 Session base、清空该次 overlay；Shell 从真实 Session 新 View 刷新本地 revision/map 后继续 export。

此版本不增加 builtin、Namespace operation、附件、服务、进程组或操作 registry。公开 `env` / `env commit` 的最终签包、审批值和 Guest 闭环由同代机器产物验收；Host 与 Native link 不能替代 Guest 结果。
