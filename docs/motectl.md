# motectl · 统一命令行与终端输出设计 v1

状态：v1 第一批已落地（2026-12-19）：TTY 下默认 Mote Grid 展示 `search`/`providers list`/`info`/`plan`/`preview`，支持 `--plain`、`--color=auto|never|always`、`--ascii`；非 TTY/管道、`--json` 和旧退出码保持兼容。第二批已落地：`--format=json-v1`（目录查询命令的单一信封、状态/错误对象、v1 退出码；`plan` 只解析目标不调用预览；`local` 暂返回 `UNSUPPORTED`）与分组 `--help`/`--version`。第三批已落地：`config`/`session`/`recover` 委托现有 `mote-config`/`mote-session-control`，`doctor` 做只读包数据库/目录/工具可用性检查（TTY 网格、管道文本、`--json`、`--format=json-v1`）。第四批已落地：`drivers check` 委托只读 `mote-hw-diag`；`history [--limit N]` 只读解析 pacman 日志（TTY/管道/`--json`/`--format=json-v1`）。第五批已落地：`install`/`remove --preview` 只读预览、实际变更仅允许交互 TTY 并委托 pkexec/pacman（JSON/json-v1/管道拒绝写入）；`remove` 不自动移除孤包；`update --preview` 只读显示本地 `pacman -Qu` 升级，完整升级仍走 `pacman -Syu`。第六批已落地：`status`（包数据库/目录/工具只读摘要）与 `performance`（只读 `/proc` 内存与负载快照，明确非性能预算成绩；缺失 `measure-session` 标 `partial`）。第七批已落地：独立 `mote-motectl` 包、meta 依赖、目标包与 ISO 构包接入。第八批已落地：`config`/`session`/`recover` 的 `--format=json-v1` 包装现有工具 `--json` 输出，授权/参数/后端失败映射 v1 错误码，写操作失败标记 `write_state=unknown`。以下终端、版本、容量、事务及错误均为示例，不是当前系统的查询结果。目标：人在终端直接得到清楚、美观的结果；程序显式选择稳定数据；同一操作只有一套业务实现。

## 1. 入口与边界

继续使用 motectl，不新建 mpm、第二套包数据库或更新守护进程。软件中心与 CLI 共享 Rust 查询、事务规划和错误类型，不互相解析展示文本。CLI 作为入口，不把配置、驱动探测或特权操作复制到 Catalog 库。只有命令被调用时才加载相应模块，帮助和版本查询不能依赖软件仓库可用。

| 命令族 | 现状 | 演进方向 |
| --- | --- | --- |
| search、providers list、info | 已有目录、详情与元数据查询 | 终端列表与详情；区分目录推荐、待验证、实际安装状态 |
| plan、preview | 已有目录目标解析、只读预览 | 前者回答“选择什么”，后者回答“实际将动哪些包” |
| local | 已有清单、审阅、构建、安装与更新检查等 | 保留语义；local remove 删除记录，不等同于卸载系统包 |
| install、remove、update、history | 拟新增 | 复用原生包事务，完整系统升级仍走 pacman -Syu |
| doctor、status、drivers、performance | 拟新增，先只读 | 调用相应能力所有者，明确未检测和受限原因 |
| config、session、recover | 拟新增 | 对接已有配置与会话工具；原入口继续可用 |

现有实现见 [src/main.rs](../src/main.rs) 与 [CLI 测试](../tests/cli.rs)。独立 [mote-motectl PKGBUILD](../packages/mote-motectl/PKGBUILD) 安装唯一所有者 `/usr/bin/motectl`；`mote-software` 仍只安装 GUI。`mote-desktop` meta 依赖 `mote-motectl` 且目标包清单包含它，旧安装通过正常 `pacman -Syu` 升级 meta 即可获得 CLI，不要求图形会话或后台常驻。

## 2. 默认就是好看的终端，不要求加参数

在交互终端直接输入 motectl 命令即采用 Mote Grid 文本排版。**不需要 --pretty 或 --json**。一行标题与结论、一条细分隔线、对齐内容、必要时一条下一步。短结果不铺满屏幕；不加开屏 Logo、彩虹渐变、圆角框、表情或每行重复前缀。下面展示无色版本，关闭颜色不丢信息。

### 搜索：先给可复制的 ID

~~~text
$ motectl search 终端
MOTE  /  软件目录                              2 项
────────────────────────────────────────────────────
ID        来源     说明
foot      extra    轻量 Wayland 终端            推荐
kitty     extra    GPU 加速终端

查看详情  motectl info foot
~~~

“推荐”不等于“已安装”。未查询本机就不显示安装状态。空结果输出“未找到匹配项”，退出 0；不输出空表格。多条结果不逐条启动 pacman 取详情。

### 详情：按阅读顺序分组

~~~text
$ motectl info foot
MOTE  /  Foot                                  推荐
────────────────────────────────────────────────────
轻量 Wayland 终端

应用 ID   foot                分类      terminal
来源      extra/foot          版本      1.28.0-2
下载      327 KiB             安装大小  960 KiB

预览安装  motectl preview foot
~~~

仅当下一个命令可用且条目允许安装时才给安装建议。元数据失败仍展示目录内容，另列“! 仓库元数据不可用 · 容量未知”。不得将未知显示为 0 B。

### 事务：先讲影响，不把预览画成已执行

~~~text
$ motectl update --preview
MOTE  /  系统更新                             仅预览
────────────────────────────────────────────────────
  +  新增   extra/fcft             3.3.0-1
  ↑  升级   mote/mote-settings     0.1.0-3 → 0.1.0-4
  -  移除   mote/example-old       1.0-1

新增 1    升级 1    移除 1
下载  4.2 MiB       磁盘变化  +8.7 MiB

! 有 1 个软件包将被移除。尚未修改系统。
~~~

新增 +、升级 ↑、降级 ↓、移除 -、替换 ↔，必须同时写动作文字。替换必须同时显示旧、新包；降级、删除和来源改变不得折叠。计划缺项时标“未解析”，不得推断为零。没有变化只输出一句。预览不提权、不写入、不询问；显示本地索引时不得冒充已同步远端。

### 健康检查与失败：让用户知道还能做什么

~~~text
$ motectl doctor
MOTE  /  系统检查                     1 项需要处理
────────────────────────────────────────────────────
  ✓  软件包数据库     可读取
  !  无线网络         未检测到可用固件
  ·  图形加速         未测试

下一步  motectl drivers check
~~~

~~~text
$ motectl install foot
MOTE  /  安装未开始                       DB_BUSY
────────────────────────────────────────────────────
另一个软件包事务正在运行。系统尚未修改。
等待该事务结束后重试：motectl install foot
~~~

仅在有证据时声明“未修改”。中断后状态不明须写“结果待核验”，不得建议盲目重试、删锁或关签名。非致命诊断不遮蔽已获得的结果。

### 窄终端：优先保留动作、对象与结果

~~~text
$ motectl info foot
MOTE / Foot
────────────────────────────
轻量 Wayland 终端
来源      extra/foot
版本      1.28.0-2
下载      327 KiB
安装大小  960 KiB
~~~

## 3. 渲染合同

- 宽度按终端显示单元计算，不按 UTF-8 字节或字符数。标题右对齐结论，数字右对齐，说明左对齐；先测可见宽度再附 ANSI。≥ 80 列可双栏，48–79 列紧凑表格，< 48 列改键值列表；限制装饰线最长 88 列。遇长 ID、版本、错误码或操作命令换行而不截断；只允许截断次要描述，不截断风险。未知宽度保守单栏。
- 默认使用终端前景、加粗标题、弱化分隔线，青色强调关键对象，绿色成功、黄色注意、红色错误。尊重浅深主题，不设背景。状态必须有文字；ASCII 模式使用 [OK]、[!]、[ERR]、[--] 与 ->。不依赖 Nerd Font。
- stdout 和 stderr 分别检测终端能力。NO_COLOR 非空禁用自动着色，TERM=dumb 禁用动态控制和样式，非 UTF-8 环境提供 ASCII 装饰；--color=auto|never|always、--ascii 为拟新增选项。结构化输出永不插入样式。转义来自包、文件名、后端与错误消息的控制字符，防止伪造新行或终端转义。
- 仅对真实进度事件更新终端状态，最多每秒 8 次，结束留一行结果。无进度不生成虚假百分比，不用后台计时器维持动画。原生交互事务接管终端时暂停绘制，不吞掉依赖冲突、替换或授权问题。
- 人类模式 stdout 为结果，stderr 为进度、警告、失败与下一步诊断。普通查询不输出欢迎语；帮助按“查询 / 变更 / 本地软件 / 诊断”分组，仅列已实现命令。默认中文，机器字段、标识符与版本不翻译。

## 4. 机器输出与向后兼容

| 调用方式 | 约定 |
| --- | --- |
| 不带格式参数，stdout 是 TTY | 自动使用 §2 排版 |
| 不带格式参数，管道或重定向 | 旧命令保留原始文本及列序；新命令使用无装饰文本，无进度回车 |
| --plain | 显式选择无装饰文本，旧命令恢复原始文本 |
| --json | 保留既有 JSON 结构与错误行为，不加统一外壳 |
| --format=json-v1 | 新协议，单个 UTF-8 JSON 对象加换行；与 --json、--plain 互斥 |

现有 search / providers list --json 顶层是数组；info 为 app、metadata、metadata_error；plan 为 specs、preview、preview_error；preview 为 specs、preview。旧 plan --json 还会尝试事务预览，普通 plan 只列目标，迁移时单独测试这一差异。旧命令出错继续写 stderr 并退出 1。旧 local 子命令逐项保留原有合同，不能统一重写。

新协议示例：
~~~json
{"schema":"motectl/v1","command":"search","status":"ok","data":{"items":[]},"warnings":[],"error":null,"exit_code":0}
~~~
~~~json
{"schema":"motectl/v1","command":"install","status":"error","data":null,"warnings":[],"error":{"code":"DB_BUSY","message":"另一个事务正在运行","retryable":true,"write_state":"none"},"exit_code":5}
~~~

- status 为 ok / partial / error / cancelled。warnings 为 code、message 对象数组。write_state 为 none / changed / unknown。code 稳定可匹配，message 可本地化。版本为字符串，容量用整数 bytes，磁盘增量有符号，未知为 null。不得记录密码、令牌、私密路径或原始环境变量。
- v1 退出码：0 完整成功或空查询，1 未分类失败，2 参数错误，3 指定对象不存在，4 结果不完整，5 事务忙，6 授权或交互条件不足，7 后端失败，8 计划变化须重审，130 主动中断。可控退出时 exit_code 与实际一致。旧命令未选择 v1 时不改历史退出码。
- v1 正常和受控失败均只向 stdout 写一个对象；子进程输出不得混入。无法安全隔离原生交互或缺少确认通道时拒绝写操作，不能因 JSON 或管道模式自动同意。解析失败且无法辨识格式时只写 stderr。

## 5. 实施与验收

1. 先冻结已有命令的文本、JSON 和退出码快照，复用 tests/cli.rs 假后端。目录查询、事务规划、执行分开；渲染器只接收结果，不调用系统命令。第一批只改 search、info、plan、preview 的 TTY 展示。
2. 用独立 RenderOptions 注入宽度、色彩、字符集及终端状态。覆盖 32/48/79/80/120 列、中文混排、长版本、空结果、缺元数据、危险控制字符、NO_COLOR、TERM=dumb、stdout 管道及 stderr 分离。断言去色后语义相同、长对象无丢失、脚本输出无装饰。
3. 再接入 json-v1、诊断及变更入口。计划变化重新确认；不并发写包数据库，不绕过 pacman 权限和签名，不批量清理孤包。GUI 和 CLI 对同一请求给出相同影响清单。测试使用假后端，真实变更只在一次性 VM 验证。
4. 打包前核对构建上下文、依赖、提版及 Desktop 源锁，验证新装与旧机完整升级后命令均可用。新增工具不要求图形会话或后台常驻。文档提交本身不触发锁更新。
