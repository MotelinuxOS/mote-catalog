# Mote Catalog · 软件目录、软件中心与静态仓库

单一数据源 `catalog.toml` 服务三个部分：安装器选装、Mote Software 软件中心、以及 Mote 自建包的静态软件仓库 CI。整个体系不新增常驻服务、不依赖自建服务器，也不替代或包装 Arch 官方仓库与 `pacman -Syu`。

```text
catalog.toml                         目录数据（id / provides / source / packages / pending / recommended）
src/                                 `mote-catalog` 共享 Rust 库 + `motectl` CLI
software/                            Mote Software（Rust + CPUI，按需运行）
packages/mote-software/PKGBUILD      标准 Arch 打包（仅 Mote 自建包）
MOTE-LICENSE.txt                     Mote 自研内容许可 1.0
upstream.toml                        需要跟踪上游发布的自建应用
scripts/                             构包、仓库校验、GitHub Pages 暂存、上游更新检测
tests/check.sh                       本地/CI 校验入口
.github/workflows/                    ci.yml · repo.yml · upstream.yml
```

## 1. 目录数据与安装器接入

`catalog.toml` 条目字段：

| 字段 | 含义 |
| --- | --- |
| `id` | 稳定唯一标识，计划中引用它 |
| `provides` | 分类/能力（如 `backup`、`terminal`、`file-manager`） |
| `source` | `core` / `extra` / `mote`；决定 `pacman` 目标前缀 |
| `packages` | 对应仓库包名；`mote` 条目由 Mote 静态仓库提供 |
| `pending` | 待验证条目，安装器与软件中心都禁止安装 |
| `recommended` | 安装器默认勾选的推荐项（当前 foot、thunar） |
| `previews` | 详情页使用的预览图名称（最多 8 个，映射内置示意 PNG） |

`mote-catalog` 库提供 `search`、`recommended_ids`、`plan`、`plan_many`、`validate_selection`。`pending = true` 的条目（当前 `vykar`）在任何入口都强制拒绝。

**mote-desktop 安装器**（`components/mote-installer`）通过路径依赖 `../../../mote-catalog` 使用同一数据源：

- 步骤 2 改为“软件选择”：搜索、分类过滤、复选框自由选择、恢复推荐、待验证禁用；选择写入不可变 `InstallPlan.software`（方案版本 2），只保存 Catalog ID，不保存任意包名/命令。
- `InstallPlan::validate` 重新调用 `Catalog::bundled().validate_selection`：拒绝未知 ID、重复、`pending` 与超过 64 项；执行器再次从内置 Catalog 解析为 `source/package` 目标。
- 执行器 `package_list` 将解析结果并入 `pacstrap` 目标（与基础 Mote 桌面包去重）；`pacman -Sp` 预检与 `pacstrap` 均由原生 `pacman` 解析官方仓库/Mote 本地仓库。目标系统保持官方 `core`/`extra`，不写回临时仓库。
- mote-desktop 的 `scripts/build-packages.sh` 会同时构包 `mote-catalog/packages/mote-software`，`mote-desktop` 依赖 `mote-software`，因此 Live 与已安装系统默认带上软件中心；mote-desktop CI 以 `${{ github.repository_owner }}/mote-catalog` 检出并链接为同级目录。

`motectl` 预览命令：

```sh
cargo run --locked -- search 备份
cargo run --locked -- info foot            # 目录字段 + pacman -Si 元数据
cargo run --locked -- plan foot kitty      # 安装目标（离线目录解析）
cargo run --locked -- preview foot         # 只读事务预览：pacman -S --print(格式)
cargo run --locked -- info foot --json     # 所有只读命令支持 --json
```

元数据与事务预览都只做只读 `pacman -Si` / `pacman -S --print` / `pacman -R --print`，不刷新索引、不改仓库配置、不提权；`pacman` 不可用或查询失败时 `info` 仍返回目录字段并附 `metadata_error`。测试可通过 `MOTE_PACMAN_BIN` 指向假 pacman（`tests/cli.rs`）。

### 可选本地构建清单（与 catalog 解耦）

`$XDG_CONFIG_HOME/mote/local-packages.toml`（默认 `~/.config/mote/local-packages.toml`）只作为未来 GitHub/AUR/本地 PKGBUILD 可选来源的用户级元数据，不参与 `catalog.toml` 白名单、安装器或默认软件目录；删除清单或本模块不影响系统。第一阶段只读：

```sh
motectl local list [--json]
motectl local show <id> [--json]
motectl local validate       # 缺失清单 = OK；非法字段/重复 id 返回非零
motectl local path
motectl local review <PKGBUILD|dir> [--json]   # 只读解析 PKGBUILD + SHA-256，不执行
motectl local record <PKGBUILD|dir> --id <id> [--source local|aur|github] [--upstream owner/repo] [--status review|built|installed|update|rebuild] [--installed-version VER] [--artifact-sha256 HEX]
motectl local diff <PKGBUILD|dir> --id <id> [--json]   # 与已审阅快照 diff
motectl local remove <id> [--json]
motectl local build <PKGBUILD|dir> --id <id> --reviewed [--dry-run] [--offline] [--json]
motectl local install <id> [--dry-run] [--json]   # 校验产物 SHA-256 + 冲突检查 + 预览 + pkexec pacman -U
motectl local fetch-aur <pkgbase> [--json]           # 只读拉取 AUR PKGBUILD 到缓存并返回审阅信息
motectl local fetch-github <owner/repo> [--ref <branch|tag>] [--json]   # 只读拉取 GitHub 仓库，不猜 release 资产
motectl local check-updates [--json]                # 只读对比 AUR/GitHub 最新 PKGBUILD 与清单/已装版本
```

清单 `version = 1`，条目字段：`id`、`name`、`description`、`source`（`aur`/`github`/`local`）、`upstream`（`owner/repo`）、`pkgbase`、`pkgbuild_sha256`、`artifact_sha256`、`installed_version`、`status`（`review`/`built`/`installed`/`update`/`rebuild`）、`checked_at`；未知字段拒绝。`local record/remove` 显式写清单（原子写、`.bak`、0600）；`record` 额外保存 `$XDG_CONFIG_HOME/mote/local-review/<id>/PKGBUILD` 审阅快照，`diff` 对比该快照，`remove` 一并清理。`local build` 要求普通用户 + `--reviewed` + `bwrap`（`bubblewrap` 可选安装，不进基线依赖），在独立工作目录用 bwrap 只读挂载 `/`、绑定工作目录运行 `makepkg`；`--offline` 追加 `--unshare-net`；只产出包与哈希，不安装、不调用 pacman、不写清单。`local install` 校验唯一产物的 SHA-256 与清单一致、拒绝与官方/[mote] 包同名覆盖、先 `pacman -U --print` 预览；实际安装通过 `pkexec --disable-internal-agent /usr/bin/pacman -U --noconfirm`，成功后清单记录 `installed` 与版本；当前只支持单产物包、本地包无签名，尚未在 GUI 暴露。`local fetch-aur/fetch-github` 只做 `git clone --depth 1` / `fetch` 到 `$XDG_CACHE_HOME/mote/local-sources/`，校验名称/ref、拒绝符号链接，返回 commit、PKGBUILD 路径与只读 review 结果；不执行 PKGBUILD、不下载 release 资产、不写清单；GitHub 仓库无 PKGBUILD 时返回 `pkgbuild: null`。`local check-updates` 只读重拉 `aur`/`github` 条目的最新 PKGBUILD，比较 `pkgbuild_sha256` 与 `pkgver-pkgrel`/`installed_version`，输出 `pkgbuild_changed`/`version_changed` 而不修改清单、不构建、不安装；`local` 来源标注无远程检查；远程检查失败时输出保留但退出码非零。边界与后续门禁见 [ADR 0007](../mote-desktop/docs/decisions/0007-local-build-sources.md)（仓库同级时）。

## 2. Mote Software · 软件中心

见 [software/README.md](software/README.md)。要点：

- Rust + CPUI 0.4.0（与 Mote 其他 CPUI 组件同一提交）；按需启动、无常驻服务、无轮询。
- 打开/刷新/操作后读取一次 `pacman -Qq` 获取已安装包；搜索与分类仅过滤内存中的内置 Catalog。
- 安装执行 `pkexec --disable-internal-agent /usr/bin/pacman -S --noconfirm --needed <repo/pkg...>`；卸载执行 `pacman -R --noconfirm <packages...>`（被依赖时由 pacman 拒绝，不删共享依赖）；不传密码、不记日志中的凭据。
- 系统更新不设独立渠道，仍由用户通过 `pacman -Syu` 或原生 Arch 工具完成；不修改 `pacman.conf`，不执行 `-Sy` 局部刷新，不调用 AUR helper。由 pacman 管理的包不得用 WML Update 等自更新库覆盖文件，更新所有权边界见发行版 ADR 0004。
- 预览：`cd software && cargo run --locked -- --preview`；非 Linux 强制预览。
- 主界面为两列卡片布局，点击卡片/“查看详情”进入**独立隔离的详情页**（`software/src/detail.rs`）：自带预览图库、缩略图切换、软件包/来源信息与安装/卸载操作；返回后保留列表搜索与分类状态。预览图来自 `software/assets/previews/` 内置示意素材，标注“界面示意预览”。
- 视觉遵循 Mote 新设计：直角（radius = 0）、细线边框与矩形网格，不使用圆角卡片或胶囊；主题色对齐当前 `mote-style` 调色板（默认鸢尾紫），软件中心使用 Crystal Store 图标。

## 3. 软件仓库 CI

只构建和发布 **Mote 自建包**；Arch 官方包不从本仓库镜像、重打或替代，用户的 `pacman -Syu` 继续直接走 Arch 官方镜像。

| 工作流 | 触发 | 行为 |
| --- | --- | --- |
| `ci.yml` | push main / PR / 手动 | Arch 容器内以非特权 `builder` 运行两套 `cargo test --locked`、脚本语法/配置检查、未签名构包、`verify-repo.sh --unsigned`、`stage-pages.sh`，上传未签名产物 |
| `repo.yml` | `v*` tag / main 手动 | `release` 受保护环境：从 `MOTE_GPG_PRIVATE_KEY` 导入临时 keyring，检出 sibling `mote-desktop`，构建并 `makepkg --sign`/`repo-add --sign` 全部 Mote 包（含 `mote-desktop` 的 branding/session/desktop/settings/software 等），校验所有签名，暂存无符号链接的 Pages 目录，由官方 `actions/deploy-pages` 发布到 GitHub Pages，并导出 `mote-keyring.asc`；在 job summary 输出 `Server = <page_url>/x86_64` |
| `upstream.yml` | 每日定时 / 手动 | 读取 `upstream.toml`，通过 GitHub API 查询上游最新 release，比较 `packages/<pkg>/PKGBUILD` 的 `pkgver` 或配置版本；创建/更新/关闭 `[upstream] <id> 上游更新` issue |

工作流事实依据（2026-12-18 查阅官方 README）：`actions/deploy-pages@v4` 输出 `page_url`，部署 job 需 `pages: write` 与 `id-token: write` 并绑定 `github-pages` environment；`actions/upload-pages-artifact@v3` 要求上传目录不含符号链接或硬链接；`actions/upload-artifact@v4` 会丢失可执行位，因此发布阶段用目录内容传输，Pages 只承载只读仓库文件。

**每个发布候选**：先推送 Catalog 提交 C，再由 Desktop 提交 D 的 mote.lock 锁住 C。审核 D 后在 release 环境设置变量 `MOTE_DESKTOP_SHA`（完整 40 位小写提交），从 C 发起发布。签名前冻结校验失败则停止，不回退默认分支。核对 signed-repo-inputs 与 ISO 的 candidate_id，见[候选维护流程](../mote-desktop/docs/mote-lock.md)。

**仓库维护者一次性设置**

1. 仓库 Settings → Pages → Source 选择 **GitHub Actions**。
2. Settings → Environments 创建 `release` 并配置 required reviewers；只在该环境设置 `MOTE_GPG_PRIVATE_KEY` secret（专用无口令签名子密钥；私钥只存受保护环境 secret，不入库/镜像/日志）。若使用带口令密钥，需要在构包前额外配置 gpg-agent，当前工作流未附带该配置。若 `mote-desktop` 仍为私有仓库，还需提供只读权限的 `MOTE_DESKTOP_READ_TOKEN` secret 供工作流检出 sibling；公开后可回退到默认 token。
3. 公钥通过后续 `mote-keyring` 包分发，并在 pacman `SigLevel = Required DatabaseOptional` 下验证；不要使用 `SigLevel = Never`。
4. 生成静态仓库 URL 后，由安装/仓库配置阶段决定何时在目标系统加入 `[mote]`（当前安装器默认只写官方仓库；设置 GitHub 变量 `MOTE_REPO_URL` 后，预览镜像构建会把它注入目标配置，见 `mote-desktop/docs/system/first-experience.md`）。

**上游检测的安全边界**：`upstream.yml` 只创建/更新 issue，不下载上游二进制、不自动写 PKGBUILD、不自动签名。上游发布标签、资产名、许可证与 SHA256 必须人工核对后进入 `packages/<name>/PKGBUILD`；提交并打 tag 后才走 `repo.yml` 的构包、测试、签名与发布。当前 `upstream.toml` 跟踪 `borgbase/vykar`（其 `catalog.toml` 条目仍为 `pending`，直到完成核实、打包、签名与审核）。

## 本地验证

```sh
cd ~/Mote-team/mote-catalog
cargo test --locked
(cd software && cargo test --locked)
bash tests/check.sh
python3 scripts/check-upstreams.py --check-config
python3 scripts/check-upstreams.py --dry-run   # 需要访问 GitHub API，不创建 issue
```

**已在本机验证**：Rust 库 4 测试、软件中心 4 测试（1 个手动快照忽略）、`tests/check.sh`、上游 `--check-config` 与 `--dry-run`（读到 vykar 最新 `v0.31.0`）、构包目录布局的离线 `cargo check --locked`。**未验证**：GitHub Actions 未在真实仓库运行；`makepkg`/`repo-add`/GPG 签名与 Pages 发布需在 Arch 测试机或 GitHub 上执行后再视为通过。mote-desktop 安装器已通过含 Catalog 依赖的 29+5 测试与静态检查。

## 授权范围

本仓库新开发并由项目方持有相应权利的 Mote 原创部分采用 [Mote 自研内容许可 1.0](MOTE-LICENSE.txt)。企业内部部署免费；商业预装、销售、付费分发须另行授权。第三方依赖（如 CPUI、Rust crate）与既有组件保留各自许可与声明；发布前须按文件核对授权与依赖兼容性。
