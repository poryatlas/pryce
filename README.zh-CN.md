<p align="center">
  <img src="assets/icon.svg" width="72" height="72" alt="Pryce">
</p>

<h1 align="center">Pryce</h1>

<p align="center">
  <strong>面向个人 AI 开发环境的极简配置与资产中枢。</strong>
</p>

<p align="center">
  <a href="README.md">English</a> · <strong>简体中文</strong>
</p>

<p align="center">
  <a href="docs/DESIGN.md">架构设计</a> ·
  <a href="docs/ROADMAP.md">路线图</a> ·
  <a href="docs/CONFIG.md">配置指南</a> ·
  <a href="docs/T3_CODE.md">T3 Code</a> ·
  <a href="docs/LESSONS_AND_HARVEST.md">前代教训与回收</a> ·
  <a href="docs/ART.md">美术说明</a> ·
  <a href="docs/credits.md">素材署名</a> ·
  <a href="CONTRIBUTING.md">参与贡献</a> ·
  <a href="SECURITY.md">安全策略</a>
</p>

<p align="center">
  <img src="assets/banners/pryce.png" width="100%" alt="Pryce · 卡吉雪夜石台上，坐轮椅的古柳老人靛蓝木刻剪影持杖驱动三具半透明冰雕（姐姐蓝与弟弟银追逐蹦跳的信使鸟冰雕），身旁卧着冰霜换色小山猪">
</p>

> **M1.5 已合入 `main`（`0.1.0-dev`）** — Linux 和 WSL2 上的 Pi Profile 已包含只读列举、诊断、JSON 报告及单 Profile 恢复。该基线通过 [PR #1](https://github.com/poryatlas/pryce/pull/1) 合并，已通过远端 Linux CI（216 项测试、格式检查、严格 Clippy 与 P0 行数限制）、另行执行的 14 项故障注入检查，以及 WSL2 x86_64 上隔离的 Pi、T3 Code、在线 npm 安装、HTTPS CONNECT 代理、PATH 遮蔽和真实 OpenAI 云端冒烟实测。原生非 WSL2 Linux 与 ARM64 实机运行仍另行跟踪。[M1.5 验证记录](docs/ROADMAP.md#m15--diagnose-recover-and-release)。
>
> M1.4 在 WSL2 x86_64 上验证了仅用 Pryce 二进制启用 Starter、通过 Pi RPC 使用项目资产和原生 MCP，以及独立的 T3 Code 回环 RPC 会话。另用两轮合成设置审计检验了只读指导流程。[M1.4 验证记录](docs/ROADMAP.md#m14--load-assets-and-check-t3-code-settings)。
>
> M1.3 在 WSL2 x86_64 上验证了经配置的代理从官方 npm registry 安装 Pi、经具名回环 HTTP 代理发送合成模型请求、并发直连 Pi RPC，以及独立的 T3 Code 回环 RPC。M1.3 验证未覆盖原生 Linux、ARM64 运行、远端 CI、外部云模型流量及 Pi 模型流量的 HTTPS CONNECT。[M1.3 验证记录](docs/ROADMAP.md#m13--handle-network-setup-and-installation)。
>
> M1.2 在 WSL2 x86_64 上实测，两个项目用不同的初始模型并发直连 Pi RPC。独立的 T3 Code 实测发现了受管模型，并在新建的 Pi RPC 会话中收到预期的流式回复。两次实测均使用回环端点和合成凭据。[M1.2 验证记录](docs/ROADMAP.md#m12--isolate-accounts-and-concurrent-projects)。

Pryce 为 **Profile** 发布具名启动入口，终端和 T3 Code 可使用同一个入口。每个 Profile（例如 `pi-work`）都有独立的 Pi 目录，供 Pi 保存原生登录态、偏好和会话。

## 试用开发版

在 Linux 或 WSL2 上准备好 Git 和包含 Cargo 的稳定版 Rust（支持 2024 版次）。Profile 管理和启动需要可用的 `/proc`。尚无标签发布。

```sh
git clone https://github.com/poryatlas/pryce.git
cd pryce
cargo run --locked -- --version
cargo run --locked -- --help
cargo test --locked
```

开发版版本为 `pryce 0.1.0-dev`。直接运行 `pryce` 或 `pryce show` 可只读列举 Profile。

## 启动第一个 Pi Profile

先构建 Pryce，再选择使用已有 Pi 或新安装。示例使用临时 HOME 和新配置进行冒烟测试。日常使用和登录请使用平时的 HOME 和持久目录。[首个 Profile 的完整步骤](docs/CONFIG.md#start-with-one-native-profile)。

`init pi-work --host pi --no-input` 补齐缺失的配置文件。`show pi-work` 分别报告配置、发布、就绪与恢复状态，并为阻断项提供修复建议。`apply pi-work --dry-run` 只读预览发布，`apply pi-work` 发布启动入口。管理命令均可在子命令前后加 `--config-dir <path>`。[目录覆盖和 Pi 查找规则](docs/CONFIG.md#m11-configuration-and-recovery)。

使用原生登录时，可运行具名 `show` 提供的已核实登录命令，再在 Pi 内输入 `/login`。脚本可给管理命令或列举加 `--json`。失败时 stdout 也只输出一个带版本的对象，stderr 为空。报告省略凭据和环境变量值，可能包含本地路径。[登录和 JSON 报告](docs/CONFIG.md#inspect-a-profile-and-sign-in)。

`--config-dir`、`PRYCE_CONFIG_DIR` 和 `PRYCE_DATA_DIR` 中的相对路径以调用管理命令时的工作目录为基准。`config.local.toml` 中 `data_dir`、`tools_dir`、`bin_dir` 和 `[hosts.pi] executable` 的相对路径以配置目录为基准。两种情况下，`~` 均按 `HOME` 展开。

配置和 Pryce 托管目录的各级路径须为真实目录。外部 Pi 的可执行入口可以是软链接。

可由 Pi 沿用原生模型默认值，也可发布初始模型选择，使用原生登录或显式凭据引用。在各项目根目录执行 `pryce apply pi-work --project .` 以注册模型选择。启动时匹配最近的已注册根目录，所选模型必须已启用且与 Profile 默认模型同账户。[六层配置与项目操作示例](docs/CONFIG.md#m12-layered-configuration)。

## 安装 Pi 或选择代理

运行 `pryce apply pi-work --install` 可通过隔离的 npm 前缀安装缺失的默认 Pi。确保 `PATH` 中有 `node` 和 `npm`（Pi 1.12.0 要求 Node.js 22.19+）。Pryce 分别报告工具安装或复用、发布与后续清理结果。可执行文件覆盖路径无效时先修正配置。`<tools_dir>/pi/current` 损坏时先修复或移走，再重试。运行 `pryce show pi-work` 检查就绪状态，再用报告中的启动入口执行 `--version`。[安装步骤](docs/CONFIG.md#install-pi-with-pryce)。

新装时，`<tools_dir>/pi` 必须位于 `data_dir` 下 `roots`、`compiled` 和 `profiles` 三棵受管树之外，项目 `overlay.json` 路径也受保护。`bin_dir = "<tools_dir>/pi"` 可用于 `pi-work` 等不冲突的启动入口，此时入口与 `current` 同级。Pryce 在 Profile 锁内复验配置和发布状态，在工具锁内复验安装目标。若报告冲突，调整 `tools_dir` 或 `bin_dir` 后重新运行 `apply pi-work --install --dry-run`。

Pi 默认继承调用进程的代理设置。可用 `off` 清除代理，或配置具名 HTTP 代理。项目本地配置可选择已定义的代理或 `off`。启动入口在 `PATH` 中时，`PRYCE_PROXY=off pi-work --version` 只覆盖本次启动。npm 使用全局代理策略。代理解析耗尽一秒总预算后，启动和安装均不会回退到直连。Profile 和项目检查通过时，即使 Pi 或凭据不可用，具名 `show` 仍可检查生效代理的静态 TCP 可达性。列举和预览均不探测。TCP 可达无法验证 Provider 流量。[代理配置示例](docs/CONFIG.md#choose-a-proxy)。

## 添加 Starter 资产

```sh
pryce init pi-work --host pi --no-input --starter
pryce apply pi-work --dry-run
pryce apply pi-work
```

执行 `apply` 前请先配置可用的 Pi。Starter 从二进制复制两份 Skill 和 T3 Code Playbook，只在创建 `config.toml` 时自动选中它们。重跑会补齐缺失文件，保留已有编辑和选择。若配置已存在，请手动合并提示中的 `[common]` 条目。设置 Starter 资产无需源码仓库或下载。项目只能从 Profile 已启用的 Skill、Prompt 和 Rule 中选择子集。MCP 服务和项目信任由 Pi 管理。[Starter 设置与资产选择](docs/CONFIG.md#start-with-the-offline-starter)。

## 检查 T3 Code 的 Provider 设置

使用已发布的 Starter Skill，也可直接提供 [T3 Code Playbook](library/playbooks/orchestrators/t3-code.md) 和两份 Markdown Skill。[`env-audit`](library/skills/env-audit/SKILL.md) 对比选定实例的启动路径、共享变量和代理设置。[`configure-env`](library/skills/configure-env/SKILL.md) 汇总通用修改步骤，单独列出各实例的例外。你在 T3 Code 里改完后可以再复查。两份 Skill 均用于只读检查和手动配置指导。[两轮合成检查](docs/T3_CODE.md#one-check-across-multiple-instances)。

在 T3 服务器上用 `pi-work` 的绝对路径启动受管 Pi。入口读取已发布的设置，无需加载 Shell 配置。需要时，Node、继承的代理变量及显式凭据源变量必须可供 Provider 进程使用。T3 设置由你管理。[启动入口与多 Provider 检查](docs/T3_CODE.md)。

## 清理与恢复

- `show` 提示可撤销或发布已中断时，先运行 `pryce apply pi-work --restore --dry-run`，再去掉 `--dry-run` 执行。主动撤销只能使用一次。清理或注销中断时，重跑原清理命令。若必需的 v2 快照缺失或被替换，请保留现场并按报告处理，不要运行 `clean`。无恢复意图记录的旧版 v1 中断需清理后重新发布。[恢复步骤及 v1 兼容边界](docs/CONFIG.md#recover-and-republish)。
- 用 `pryce clean pi-work --dry-run` 预览清理。移动已发布路径前，按原登记清理。若能确认全部受管产物均已缺失，全量清理仍可重置可信发布，之后可重新 `apply`。全量清理撤销恢复资格，保留工具、配置及原生 `roots/` 下的登录和会话。`clean --project .` 只注销该根目录的登记，并使含该登记的快照失去恢复资格。遇到替换文件冲突时，保留文件并按报告处理。[清理与恢复](docs/CONFIG.md#recover-and-republish) · [项目恢复步骤](docs/CONFIG.md#check-what-will-actually-run)。
- 若 `apply` 报告新版 Profile 已生效、过期资产清理失败，移走报错所指的冲突项，再重跑同一条 `apply`。`show` 会提示清理待完成。输入未变时，重试会保留当前发布。[资产容量与清理](docs/CONFIG.md#asset-capacity-and-cleanup)。

## 后续计划

Rust 宿主适配器仅限 `pi`、`omp` 和 `dsh`，P0 保留四个管理命令。M1.5 生产 Rust 硬上限为 7,750 行，达到 6,200 行时复核。M2 前审查精简方案，为后续宿主和平台留出空间。P0 目标为 7,000 行，硬上限为 8,000 行。可选观测属于后续里程碑，单独计入其预算。[生产代码预算](docs/DESIGN.md#production-budget)。

## 文档索引

- [架构设计](docs/DESIGN.md)与[路线图](docs/ROADMAP.md) — 优先打通 Linux / WSL2 上的 Pi，再接入 OMP 和 DSH，随后推进可选观测、macOS / Windows 原生支持和稳定分发。
- [Skill 与 Playbook 编写规范](docs/SKILLS.md) — 每种工具编写一份 Playbook，复用两份通用 Skill 完成只读检查、配置指导和修改后复查。现有范例为 T3 Code，Codex CLI、Claude Code 和 AGY 计划在 M2 接入。
- [前代教训与回收](docs/LESSONS_AND_HARVEST.md) — Sheba 和 Rotom 的范围取舍与回归场景。
- [美术说明](docs/ART.md)与[署名记录](docs/credits.md) — 徽章版本、横幅源文件与素材归属。
- [贡献指南](CONTRIBUTING.md)与[安全策略](SECURITY.md) — 校验方式、贡献流程和私下报告渠道。

## 许可证

Pryce 的代码和文档采用 [MIT 许可证](LICENSE)。图标、横幅和第三方角色元素的使用说明见[美术署名记录](docs/credits.md#reuse)。
