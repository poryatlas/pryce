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

> **M1.3 开发版** — Pi Profile 新增代理选择与显式安装。WSL2 x86_64 已验证经配置的代理从官方 npm registry 安装 Pi、经具名回环 HTTP 代理发送合成模型请求、并发直连 Pi RPC，以及独立的 T3 Code 回环 RPC。本候选尚未验证原生 Linux、ARM64 运行、远端 CI、外部云模型流量及 Pi 模型流量的 HTTPS CONNECT。[M1.3 验证记录](docs/ROADMAP.md#m13--handle-network-setup-and-installation)。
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

开发版版本为 `pryce 0.1.0-dev`。直接运行 `pryce` 也会显示帮助。

## 启动第一个 Pi Profile

先构建 Pryce，再选择使用已有 Pi 或新安装。示例使用临时 HOME 和新配置进行冒烟测试。日常使用和登录请使用平时的 HOME 和持久目录。[首个 Profile 的完整步骤](docs/CONFIG.md#start-with-one-native-profile)。

`init pi-work --host pi --no-input` 补齐缺失的配置文件。`show pi-work` 分别报告配置有效性、发布状态和可执行文件是否就绪。`apply pi-work --dry-run` 只读预览发布，`apply pi-work` 发布启动入口。用 `clean pi-work --dry-run` 预览清理。四条命令均可在子命令前后加 `--config-dir <path>`。详见[目录覆盖和 Pi 查找规则](docs/CONFIG.md#m11-configuration-and-recovery)。

发布检查失败时，`show` 只验证源配置及指定项目。源配置通过验证时报告 `valid`，有误时报告 `invalid`，证据不足时报告 `unknown`。归属错误优先。此时跳过凭据读取和代理探测，并以非零状态退出。[恢复步骤](docs/CONFIG.md#recover-and-republish)。

`--config-dir`、`PRYCE_CONFIG_DIR` 和 `PRYCE_DATA_DIR` 中的相对路径以调用管理命令时的工作目录为基准。`config.local.toml` 中 `data_dir`、`tools_dir`、`bin_dir` 和 `[hosts.pi] executable` 的相对路径以配置目录为基准。两种情况下，`~` 均按 `HOME` 展开。

配置和 Pryce 托管目录的各级路径须为真实目录。外部 Pi 的可执行入口可以是软链接。

可由 Pi 沿用原生模型默认值，也可发布初始模型选择，使用原生登录或显式凭据引用。在各项目根目录执行 `pryce apply pi-work --project .` 以注册模型选择。启动时匹配最近的已注册根目录，所选模型必须已启用且与 Profile 默认模型同账户。[六层配置与项目操作示例](docs/CONFIG.md#m12-layered-configuration)。

## 安装 Pi 或选择代理

运行 `pryce apply pi-work --install` 可通过隔离的 npm 前缀安装缺失的默认 Pi。确保 `PATH` 中有 `node` 和 `npm`（Pi 1.12.0 要求 Node.js 22.19+）。Pryce 会复用已有可用的 Pi。可执行文件覆盖路径无效时先修正配置。`<tools_dir>/pi/current` 损坏时先修复或移走，再重试。修复后，`Profile is already current.` 描述的是 Profile 的发布状态。运行 `pryce show pi-work` 确认 `Pi: ready`，再用报告中的启动入口执行 `--version`。`clean` 保留工具和原生状态。[安装步骤](docs/CONFIG.md#install-pi-with-pryce)。

新装时，`<tools_dir>/pi` 必须位于 `data_dir` 下 `roots`、`compiled` 和 `profiles` 三棵受管树之外，项目 `overlay.json` 路径也受保护。`bin_dir = "<tools_dir>/pi"` 可用于 `pi-work` 等不冲突的启动入口，此时入口与 `current` 同级。Pryce 在 Profile 锁内复验配置和发布状态，在工具锁内复验安装目标。若报告冲突，调整 `tools_dir` 或 `bin_dir` 后重新运行 `apply pi-work --install --dry-run`。

Pi 默认继承调用进程的代理设置。可用 `off` 清除代理，或配置具名 HTTP 代理。项目本地配置可选择已定义的代理或 `off`。启动入口在 `PATH` 中时，`PRYCE_PROXY=off pi-work --version` 只覆盖本次启动。npm 使用全局代理策略。代理解析耗尽一秒总预算时报错，启动和安装均不会回退到直连。`show` 可检查静态候选的 TCP 可达性，预览不探测、不安装。TCP 可达无法验证 Provider 流量。[代理配置示例](docs/CONFIG.md#choose-a-proxy)。

## 检查 T3 Code 的 Provider 设置

[T3 Code Playbook](library/playbooks/orchestrators/t3-code.md) 配合两份通用 Skill 使用，后续 Codex CLI 和 AGY 也会复用。[`env-audit`](library/skills/env-audit/SKILL.md) 可一次检查多个实例的启动路径、共享变量和代理设置，全程只读。[`configure-env`](library/skills/configure-env/SKILL.md) 汇总通用修改步骤，单独列出各实例的例外。你在 T3 Code 里改完后可以再复查。两份 Skill 都不会写入 T3 设置或重启服务。

在 T3 服务器上用 `pi-work` 的绝对路径启动受管 Pi。入口读取已发布的设置，无需加载 Shell 配置。需要时，Node、继承的代理变量及显式凭据源变量必须可供 Provider 进程使用。T3 设置由你管理。[启动入口与多 Provider 检查](docs/T3_CODE.md)。

## 清理与恢复

- 路径固定时，配置变更可直接用 `apply` 发布。移动已发布路径前、发布中断后，或修复缺失的受管 Pi provider 条目时，先用原配置清理整个 Profile，再重新发布。`clean` 保留原生运行目录和归属记录。[恢复步骤](docs/CONFIG.md#recover-and-republish)。
- 项目覆盖文件缺失或过期时，执行启动入口报错中给出的发布命令。`clean --project .` 只注销该根目录的登记，遇到冲突会保留原文件和登记。清理整个 Profile 时仍会移除其他匹配产物，并保留冲突记录。先移走报错所指的覆盖文件，再执行同一条清理命令，然后重新发布。[项目恢复步骤](docs/CONFIG.md#check-what-will-actually-run)。

## 后续计划

资产与 starter 选项计划于 M1.4。统一 `show` 诊断、安装反馈、JSON 输出、裸命令列举及快照恢复计划于 M1.5。Rust 宿主适配器仅限 `pi`、`omp` 和 `dsh`，P0 保留四个管理命令。M1.3 生产 Rust 实测 4,059 行，临时可用额度为 4,150 行。P0 总目标 4,000 行，硬上限 5,000 行。可选观测属于后续里程碑。[生产代码预算](docs/DESIGN.md#production-budget)。

## 文档索引

- [架构设计](docs/DESIGN.md)与[路线图](docs/ROADMAP.md) — 优先打通 Linux / WSL2 上的 Pi，再接入 OMP 和 DSH，随后推进可选观测、macOS / Windows 原生支持和稳定分发。
- [Skill 与 Playbook 编写规范](docs/SKILLS.md) — 每种工具编写一份 Playbook，复用两份通用 Skill 完成只读检查、配置指导和修改后复查。现有范例为 T3 Code，Codex CLI、Claude Code 和 AGY 计划在 M2 接入。
- [前代教训与回收](docs/LESSONS_AND_HARVEST.md) — Sheba 和 Rotom 的范围取舍与回归场景。
- [美术说明](docs/ART.md)与[署名记录](docs/credits.md) — 徽章版本、横幅源文件与素材归属。
- [贡献指南](CONTRIBUTING.md)与[安全策略](SECURITY.md) — 校验方式、贡献流程和私下报告渠道。

## 许可证

Pryce 的代码和文档采用 [MIT 许可证](LICENSE)。图标、横幅和第三方角色元素的使用说明见[美术署名记录](docs/credits.md#reuse)。
