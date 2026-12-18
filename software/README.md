# Mote Software · 软件中心

Rust + CPUI 0.4.0 的轻量软件中心。按需打开，无常驻服务、无后台轮询、无自建服务器；安装/卸载直接调用 Arch 原生 `pacman`，保持原生仓库与 `pacman -Syu` 工作流。

- 预览：`cargo run --locked -- --preview`（非 Linux 自动预览，不执行命令）。
- 实机：Linux 上以当前用户运行；安装/卸载通过 `pkexec --disable-internal-agent /usr/bin/pacman ...`，由桌面 polkit 代理授权。不保存或传递密码。
- 主界面两列卡片；详情页是独立隔离路由（`detail.rs`），包含示意预览图库、缩略图切换、软件包/来源信息和安装/卸载按钮；返回后保留原搜索与分类。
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
