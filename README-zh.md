# Claude Code + NVIDIA NIM Free Tier — 项目模板

[ENGLISH](./README.md)
| [한국어](./README-ko.md)
| [中文版](./README-zh.md)
| [日本語版](./README-ja.md)

一个面向与 [Claude Code](https://claude.com/claude-code) 和 **NVIDIA NIM free hosted tier**（`https://integrate.api.nvidia.com/v1`）协同开发的项目的入门模板。

模板中包含一份 `CLAUDE.md`，记录了 free tier 的 API 限制与数据隐私规则；还包含一套 `.claude/` 配置，通过 Claude Code 钩子与权限，**机械化地强制执行**其中最重要的两条——端点拦截与速率限制。

## 包含内容

```
├── CLAUDE.md                          # 面向智能体的 API 限制与隐私规则
├── README*.md                         # 项目文档（英文 / 韩文 / 中文 / 日文）
├── CONTRIBUTING.md                    # 模板仓库的文档与维护规则
├── LICENSE                            # MIT 许可证
└── .claude/
    ├── settings.json                  # 权限 + 钩子接线
    └── hooks/
        ├── block-nim-endpoint.sh      # 拦截发往 NIM 端点的直接请求
        └── rate-limit.sh              # 近似强制 40 RPM 上限
```

## 为什么需要

NVIDIA NIM free tier 有两个特性，在与编码智能体搭配使用时尤为重要：

1. **数据隐私** — NVIDIA 可能会将通过 free tier 提交的提示与响应用于模型训练或改进。请勿向其发送敏感、公司内部或专有的代码/数据。
2. **速率限制** — 每分钟最多 **40 个请求（RPM）**。收到 429 响应时必须以指数退避方式等待。

仅靠基于提示的规则，智能体（人也是如此）很容易遗忘。本模板将关键规则强制应用到工具本身，因此即使智能体行为异常，规则依然有效。

## 强制机制

| 规则                                             | 机制                                                                              | 行为                                                                                                                                                                                                           |
| ------------------------------------------------ | --------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| 禁止直接调用 NIM 端点                            | `PreToolUse` 钩子（[block-nim-endpoint.sh](.claude/hooks/block-nim-endpoint.sh)） | 以 URL 形式（如 `curl https://...`、`base_url` 字符串）指向 `integrate.api.nvidia.com` 的 Bash 命令会在执行前被拦截。仅在文本中提及主机名的本地命令（如 `grep -rn "integrate.api.nvidia.com" src/`）会正常通过 |
| 禁止直接调用 NIM 端点                            | 权限拒绝（[settings.json](.claude/settings.json)）                                | 对该域名的 `WebFetch` 直接被拒绝                                                                                                                                                                               |
| 运行 Workflow                                    | 权限拒绝（[settings.json](.claude/settings.json)）                                | 拒绝 `Workflow` 工具，因为它会成倍增加 API 请求                                                                                                                                                                |
| 40 RPM 上限（近似）                              | `UserPromptSubmit` 钩子（[rate-limit.sh](.claude/hooks/rate-limit.sh)）           | 按会话统计 60 秒滚动窗口内的用户提示数（状态存储在 `TMPDIR`）。第 41 条提示会被拦截并显示等待时间；从第 35 条起向用户显示警告                                                                                  |
| 批量执行工具调用、按顺序运行子智能体、429 时退避 | `CLAUDE.md`（提示词层面）                                                         | 软性指导——非机械化强制                                                                                                                                                                                         |

## 快速开始

1. 将本仓库用作 GitHub 模板（**Use this template** 按钮），或克隆它来开始一个新项目：

   ```bash
   git clone https://github.com/leekyuhyuk/claude-code-nim-template.git <new-project>
   cd <new-project>
   ```

   如果没有使用模板按钮而是直接克隆了仓库，请在首次推送前将远程指向您自己的仓库：

   ```bash
   git remote set-url origin https://github.com/<you>/<new-project>.git
   ```

2. 确保钩子脚本具有可执行权限（默认已有；手动复制文件后请重新检查）：

   ```bash
   chmod +x .claude/hooks/*.sh
   ```

3. 在项目目录中启动 Claude Code。`CLAUDE.md` 中的规则会自动加载，钩子从第一个会话起即生效。

4. 像平常一样开发项目——将你的源代码、构建/测试命令和架构说明添加到 `CLAUDE.md` 中，以便未来的智能体会话能够利用这些上下文。克隆得到的 README 文件和 `CONTRIBUTING.md` 描述的是模板本身；请将它们替换为您自己的项目文档。

## 自定义

- **不同的 RPM 上限** — 修改 `.claude/hooks/rate-limit.sh` 中的阈值（`-gt 40` 拦截，`-ge 35` 警告）以及 `CLAUDE.md` 中的对应说明。
- **付费层或其他提供商** — 隐私警告与速率限制仅适用于 free tier。如果不适用，请删除 `CLAUDE.md` 中的规则部分以及 `.claude/` 中的钩子/权限。
- **不同的模型配置** — `.claude/settings.json` 目前仅包含权限和钩子；可根据需要添加你的模型/环境配置。

## 限制（使用前必读）

- **无法拦截智能体会话自身的模型流量。** 如果 Claude Code 本身通过 NIM 网关路由，你输入的每条提示（包括粘贴的敏感代码）都会发送给 NVIDIA。钩子只能阻止智能体*通过其工具向端点发出额外请求*。会话内容的隐私最终取决于键盘前的你。
- **RPM 强制是近似值。** 钩子统计的是*用户提示数*，而非实际 API 请求。子智能体运行和多轮循环会在不增加计数器的情况下成倍增加实际请求。`CLAUDE.md` 指示智能体按顺序运行子智能体并批量执行工具调用，但这一部分属于提示词层面，并非强制。
- **Bash 拦截采用 URL 上下文匹配，并非无懈可击。** 钩子只拦截域名以 URL 形式出现的命令，因此本地搜索（如 `grep -rn "integrate.api.nvidia.com" src/`）不会被拦截。作为交换，动态拼接主机名（变量、编码）的命令，或通过不带 URL 的头部指定目标（如 `curl -H 'Host: integrate.api.nvidia.com' ...`）的变体可能绕过钩子。但它能可靠地拦截最常见的错误场景：直接调用 `curl https://integrate.api.nvidia.com/...`，或将 `base_url` 指向该域名。

## 致谢

本模板由 [Alishahryar1](https://github.com/Alishahryar1) 的 [free-claude-code](https://github.com/alishahryar1/free-claude-code) 构建，运行于 NVIDIA NIM free tier 提供的 **GLM 5.3 Flash**。
