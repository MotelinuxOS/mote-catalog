# 授权边界（mote-catalog）

本仓库的许可不是统一的“整个项目一个开源许可证”。按文件区分：

- **Mote 原创部分**（`catalog.toml` 的原创元数据/描述、`src/`、`software/` 中由项目方持有权利的代码、原创预览素材等）按 [MOTE-LICENSE.txt](MOTE-LICENSE.txt) 发布：源码可见（source available），**不是 OSI 认证的开源许可**，商业预装、销售和有偿分发保留限制。
- **第三方组件**继续适用自身许可，例如：
  - CPUI（锁定上游 commit）为 Apache-2.0（见 mote-desktop `docs/cpui-migration-evidence/M0/M0.1-environment.md` 的核实记录）；
  - Rust crates 以 `Cargo.lock` 与各 crate 元数据为准（MIT/Apache-2.0/BSD/ISC 等）；
  - 目录引用的 Arch 官方包（core/extra）不在本仓库重新授权，其许可由对应 Arch 包/上游提供；
  - AUR/GitHub 本地构建来源不由本仓库授予许可，用户/维护者必须自行核对上游许可与 PKGBUILD 声明。
- `packages/mote-software/MOTE-LICENSE.txt` 只覆盖该 Mote 包的原创部分；其二进制链接的 CPUI/Rust 依赖、以及可选上游组件仍按各自许可处理。
- 不得把 Mote 许可的商业限制附加到 GPL/Apache/MIT 等第三方代码上；GPL 代码如进入发布物，必须作为独立 GPL 合规处理并提供对应源码/通知。
- 发布前按文件核对 `license=`、`/usr/share/licenses`、NOTICE 与源码义务；当前 `mote-software` 包只安装 MOTE-LICENSE，尚未生成 CPUI/Rust 第三方通知清单，公开二进制发布前必须补齐。

更完整的边界、禁止事项与发布清单见 mote-desktop 的 [授权边界文档](../mote-desktop/docs/licensing.md)。
