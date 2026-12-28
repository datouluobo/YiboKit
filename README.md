# 拾巧 · YiboKit

简体中文 | [English](README.en.md)

拾巧是一套 Windows 桌面效率工具。你可以用缩略词输入常用文本，按自己的习惯映射按键，也可以连接自建的 NAS 服务，在设备间同步配置和传输内容。

## 常用功能

- **灵思**：管理词库，按触发词或替换内容搜索词条。
- **键谱与规则**：设置键位映射，管理应用规则。
- **烽火**：在设备间同步和传输文本、图片与文件。
- **接入**：从桌面端直接测试第三方 API，管理本地转发设置。

## 下载与部署

- [GitHub Releases](https://github.com/datouluobo/YiboKit/releases)：Windows x64 安装包及服务端发布文件。
- [服务端说明](server/README.md) · [NAS 部署指南](docs/NAS部署指南.md) · [功能摘要](docs/features_summary.md)

## 仓库结构

- `core/`：Rust 共享能力层
- `desktop/`：Tauri + React 桌面端
- `server/`：Go 服务端及 Docker 部署文件
- `docs/`：产品、部署与历史工程文档
