# `evals/` — Super-agent 评测基准数据集（非 Workstation 产品代码）

> 本目录下的 `.js` / `.mjs` 文件是**评测测试语料（testdata）**，不是 Workstation 的实现代码，也不参与 `workstation-server` 或桌面 App 的编译与运行（`.gitattributes` 已将其标记为 `linguist-vendored`）。

为什么这里会有 JS / `.mjs`：

1. **评测题目本身是被测代码工程**：`evals/v0/fixtures/**` 和 `evals/v1/...` 下的小 `src/index.js` 是刻意注入 bug 的小型 JavaScript 工程（如重试抖动、合并区间、Android/iOS 语义模拟题等），用来测试 Super-agent 在「发送任务 → 自主修复 → 通过隐藏测试」上的能力。把这些被测题目改成 Rust 就没有「修 JS 题」的评测意义了，因此原样保留。
2. **隐藏判分脚本使用 Node 运行**：`evals/v1/hidden-checks/*.mjs`（约 61 个）是评测批改脚本，用来在被测 JS 工程目录上执行断言判分。它们只在评测某道题时由评测器调用，绝不进入日常开发、桌面客户端或后台服务运行时。

当前 Workstation 产品源码与运行时的语言分工见根目录 [`README.md`](../README.md)、[`docs/standards/README.md`](../docs/standards/README.md) 与 [`docs/architecture/nsh-desktop-client-implementation.md`](../docs/architecture/nsh-desktop-client-implementation.md)。
