# Mote Software · 软件中心

Rust + CPUI 0.4.0 的轻量软件中心。按需打开，无常驻服务、无后台轮询、无自建服务器；安装/卸载直接调用 Arch 原生 `pacman`，保持原生仓库与 `pacman -Syu` 工作流。

- 预览：`cargo run --locked -- --preview`（非 Linux 自动预览，不执行命令）。
- 实机：Linux 上以当前用户运行；安装/卸载通过 `pkexec --disable-internal-agent /usr/bin/pacman ...`，由桌面 polkit 代理授权。不保存或传递密码。
- 主界面两列卡片；详情页是独立隔离路由（`detail.rs`），包含示意预览图库、缩略图切换、软件包/来源信息、**pacman 元数据卡**（版本、仓库、下载/安装大小、许可、依赖）、**事务计划预览**（`pacman -S/R --print` 只读解析，显示包数/下载大小/前几项）和安装/卸载按钮；返回后保留原搜索与分类。
- 安装/卸载改为两步确认：第一次点击只生成/展示事务预览与“确认安装/确认卸载”，确认后才执行原有 `pkexec pacman` 流程；取消不修改系统。元数据与计划在进入详情时由后台线程一次性读取（`mote_catalog::package_infos` / `preview_install` / `preview_remove`），失败时显示原因但不阻断已有操作，不刷新索引、不改仓库配置。
- 预览模式使用固定演示元数据与事务计划，不读取或执行 pacman。
- 顶栏「本地来源」进入只读审阅页（`local_page.rs`）：读取 `$XDG_CONFIG_HOME/mote/local-packages.toml` 列出本地可选来源条目，显示清单字段、已审阅快照解析（pkgver/depends/license 等）与 PKGBUILD 文本；不执行构建、fetch、安装或修改清单，相关操作仍需显式使用 `motectl local ...`（ADR 0007）。预览模式展示内置示例条目。
- 已安装状态来自一次 `pacman -Qq`（打开/刷新/操作后），不轮询；搜索与分类在内存中过滤内置 `catalog.toml`。
- 待验证（`pending = true`）条目显示“待验证”，不能安装。卸载只对当前目录条目的包名执行 `pacman -R --noconfirm`，若被其他包依赖由 pacman 拒绝，不擅自删除共享依赖。
- 系统更新不设独立渠道；界面底部保留提示，继续使用 `pacman -Syu`。

## 测试

```sh
cd software
cargo test --locked
```

`catalog.toml` 是同一仓库内的安装器与软件中心共享数据源；安装器通过 `mote-catalog` 库读取并写入不可变安装方案。

## 设计与许可

界面采用直角（theme radius = 0）、细线边框、矩形网格与字重层次，不使用圆角卡片或胶囊标签；图标使用 Mote Crystal 的 `mote-store` 图样。新增原创内容遵循 [Mote 自研内容许可 1.0](../MOTE-LICENSE.txt)，第三方依赖保留其自身许可。
