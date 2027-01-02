<p align="center">
  <img src="docs/design/brand/logo-mark-on-tile.svg" width="80" height="80" alt="Workstation Logo" />
</p>

<h1 align="center">Workstation</h1>

<p align="center">个人 AI Super-agent 开发工作台（Rust 常驻后端 + 原生 macOS 桌面客户端）</p>

<p align="center">
  <a href="https://github.com/ToBeDefined/Workstation/actions/workflows/ci.yml"><img src="https://github.com/ToBeDefined/Workstation/actions/workflows/ci.yml/badge.svg?branch=main" alt="CI" /></a>
  <img src="https://img.shields.io/badge/platform-macOS-000000" alt="Platform: macOS" />
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-blue" alt="License: MIT" /></a>
</p>

> 命名约定：产品标识统一使用完整词 **`workstation` / `Workstation` / `WORKSTATION`**，不使用 `wb` / `ws` 缩写；完整规则见 [开发与构建指南](docs/guides/development.md#品牌与标识命名约定)。

## 简介

Workstation 是一个运行在 macOS 上的 AI 编程任务工作台。任务闭环由常驻后台服务 `workstation-server` 负责执行与持久化，原生桌面 App、Tern 插件和命令行工具作为平级客户端接入。

具体功能特性与使用说明请阅读 [使用指南](docs/guides/user-guide.md)。

## 快速开始

环境要求：macOS、Rust stable 1.99+（含 `rustfmt`、`clippy`）、`python3`（构建与核心测试不需要 Node.js）。

```bash
git clone https://github.com/ToBeDefined/Workstation.git
cd Workstation

make install-hooks   # 安装 Git pre-commit 钩子
make build           # 编译服务端、CLI 与桌面 App
make install-local   # 安装本机常驻服务（launchd）、CLI（~/.workstation/bin/workstation）与桌面 App
make app             # 可选：仅打包 release 版 dist/desktop/Workstation.app
```

若不想修改系统 launchd 或 Tern 配置，也可以隔离演示模式启动：

```bash
bash scripts/run-demo.sh          # 启动演示环境
bash scripts/run-demo.sh --stop   # 停止演示环境
```

详细安装步骤与 CLI 用法见 [使用指南](docs/guides/user-guide.md)。

## 文档

- [文档总览](docs/README.md)：仓库全部现行规范、指南、架构与设计资产索引
- [架构与工程约束规范](docs/standards/README.md)：服务端 Clean 分层、桌面端 Feature Slice MVI、四层 UI 控件库体系与代码准入红线
- [使用指南](docs/guides/user-guide.md)：功能特性、安装运行、CLI、工作流 DAG 与移动验证
- [开发与构建指南](docs/guides/development.md)：目录结构、测试与离线自验、命名约定
- [本机安装与远程安全手册](docs/architecture/remote-security-and-macos-setup.md)：launchd 部署、远程 WSS/TLS 与鉴权
- [桌面客户端实现](docs/architecture/nsh-desktop-client-implementation.md) · [移动与工作流架构](docs/architecture/mobile-and-workflow-pipeline.md)
- [协议与 RPC 契约](docs/architecture/protocol-and-rpc-contract.md) · [JSON Schemas](contracts/workstation-server-schemas.json)
- [贡献者指南](AGENTS.md)：Git 钩子、代码规范与本地 CI 对齐命令

## 开发

```bash
make lint    # 格式与 Clippy / 脚本语法检查
make test    # 构建、架构守护与测试
make verify  # 完整离线自验
```

## License

基于 [MIT License](LICENSE) 开源。
