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

> **M1.1 开发中** — Rust 开发版可以查看帮助和版本。两份 Markdown Skill 和 T3 Code 操作指南可直接使用。Profile 管理命令和宿主启动入口仍在规划中，尚未发布正式版本。

Pryce 的目标是让终端和 T3 Code 使用同一套 Agent 配置。一个 **Profile** 代表一个独立身份，例如 `pi-work`。两个项目可以共享它的登录态，同时使用各自的模型和资源，具体取决于宿主支持的能力。

## 试用开发版

在 Linux 或 WSL2 上准备好 Git 和包含 Cargo 的稳定版 Rust（支持 2024 版次）。无需安装宿主或配置凭据。

```sh
git clone https://github.com/poryatlas/pryce.git
cd pryce
cargo run --locked -- --version
cargo run --locked -- --help
cargo test --locked
```

预期看到 `pryce 0.1.0-dev`、简短的使用说明和通过的 CLI 测试。不带参数运行也会显示帮助。这些检查不会修改 Agent 设置。

## 规划中的管理范围

- **Profile** — `apply` 时编译配置。目录默认遵循平台惯例，也可通过 `--config-dir` 或 `PRYCE_CONFIG_DIR` 指定。启动入口无需加载 Shell 配置就能找到编译产物。宿主程序独立安装。
- **共享设置** — 仓库维护通用的 Skills、Rules、Prompts 和 Playbooks。`init --starter` 释放可离线使用的静态资源，在 `config.toml` 中编辑加载名录，本机例外单独维护。
- **范围限制** — 只有 `pi`、`omp`、`dsh` 拥有 Rust 宿主适配器。P0 生产代码目标 4,000 行，硬上限 5,000 行，仅保留四个子命令。周边工具通过 Markdown Playbooks 和 Skills 管理。后续可选观测功能可只读汇总 Codex 和 Claude Code 用量。

## M1 规划工作流

```sh
pryce init pi-work --host pi --starter
pryce show pi-work
pryce apply pi-work --dry-run
pryce apply pi-work --install
pi-work
```

首次使用时，若 Pi 尚未安装，可以指定已有程序路径或通过 `--install` 请求安装。裸命令 `pryce` 和 `show` 分别展示配置有效性、变更是否已应用和运行条件是否就绪。在项目根目录执行 `pryce apply pi-work --project .` 登记项目覆盖。详见[配置示例](docs/CONFIG.md)。

## 检查 T3 Code 的 Provider 设置

[T3 Code Playbook](library/playbooks/orchestrators/t3-code.md) 配合两份通用 Skill 使用，后续 Codex CLI 和 AGY 也会复用。[`env-audit`](library/skills/env-audit/SKILL.md) 可一次检查多个实例的启动路径、共享变量和代理设置，全程只读。[`configure-env`](library/skills/configure-env/SKILL.md) 汇总通用修改步骤，单独列出各实例的例外。你在 T3 Code 里改完后可以再复查。两份 Skill 都不会写入 T3 设置或重启服务。

详见[多 Provider 配置示例](docs/T3_CODE.md)。按 M1 设计，受管 Pi 实例的 **Command** 指向 T3 服务器上 `pi-work` 的绝对路径，即可通过启动入口获得共享变量，无需在 T3 重复填写。其他独立 Provider 只用这些值做检查对照。

## 规划中的安全、备份与恢复

- 使用 `apply --dry-run` 预览。每个 Profile 在 `<data_dir>/compiled/backups/last/<profile>/` 保留上一代托管内容。用 `pryce apply pi-work --restore --dry-run` 预览恢复，去掉 `--dry-run` 后执行。
- `clean` 仅移除仍与登记信息匹配的启动入口和可再生产物，保留宿主运行根、登录态、会话、用户偏好、备份和源配置。
- 凭据由原生宿主、指定的环境变量或权限为 `0600` 的私有 `secrets.toml` 提供。显式账号发生冲突时应停止使用该绑定。禁止跨 Provider 复制密钥。详见[安全策略](SECURITY.md)。

## 文档索引

- [架构设计](docs/DESIGN.md)与[路线图](docs/ROADMAP.md) — 优先打通 Linux / WSL2 上的 Pi，再接入 OMP 和 DSH，随后推进可选观测、macOS / Windows 原生支持和稳定分发。
- [Skill 与 Playbook 编写规范](docs/SKILLS.md) — 每种工具编写一份 Playbook，复用两份通用 Skill 完成只读检查、配置指导和修改后复查。现有范例为 T3 Code，Codex CLI、Claude Code 和 AGY 计划在 M2 接入。
- [前代教训与回收](docs/LESSONS_AND_HARVEST.md) — Sheba 和 Rotom 的范围取舍与回归场景。
- [美术说明](docs/ART.md)与[署名记录](docs/credits.md) — 徽章版本、横幅源文件与素材归属。
- [贡献指南](CONTRIBUTING.md)与[安全策略](SECURITY.md) — 校验方式、贡献流程和私下报告渠道。

## 许可证

Pryce 的代码和文档采用 [MIT 许可证](LICENSE)。图标、横幅和第三方角色元素的使用说明见[美术署名记录](docs/credits.md#reuse)。
