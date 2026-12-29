# AGENTS.md

## Yibo 维护入口

2026-12-29 起，YiboKit采用 YiboFoundation 第一版 2026-12-29 修订（固定提交 `b140e23737214e70f089b5b5e5f9be0760b385bb`）。维护者先读 [公共入口](../../YiboFoundation/Global/AGENTS.md) 和 [产品总则](../../YiboFoundation/产品总则.md)。目录不同则向上找 YiboFoundation；版本不符时从该提交读取。无法核对时列明未验证项，不宣称通过。外部贡献和构建无需私库权限。

产品范围见 [项目说明](docs/specs-v2.md)。单品加严要求继续执行。按总则第 8 节登记产品和例外；交付记录写明采用提交、影响范围、第 7 节逐项结论与证据、待验项及例外复查时间。

## 项目定位

拾巧 · YiboKit 当前是桌面优先的本地生产力工具：

- `core/`：Rust 共享能力层
- `desktop/`：Tauri + React 桌面端
- `server/`：登录、认证、设备管理、配置保存与同步（部署在 NAS）

终端（Vibe Console / 会话）、Codex 连接（工作台、agent_bridge、`core/src/agent_host/`）、远程会话信令与移动端（`mobile/`）已于 2026-12-26 移除，见 `docs/2026-12-24-精简改造方案.md`。不要再按远程开发产品理解本仓库。

## 当前产品边界

当前应按 [docs/specs-v2.md](docs/specs-v2.md) 理解产品范围。

保留模块：

- `FlowSnap`
- `FlowHint`
- `FlowSync`
- `FlowDrop`
- `FlowRules`
- `FlowKeys`
- `FlowProbe`
- `Settings`

约束：

- `FlowProbe` 只是桌面端本机直连第三方 API 的测试工具，不是主业务链路。
- `server/` 不是 AI 网关，不负责第三方模型代理。
- 不要默认把旧页面、旧目录或残留文件当作当前产品承诺。

## 目录职责

- `core/src/hook_manager.rs`、`core/src/clipboard.rs`：输入捕获和剪贴板核心热点
- `desktop/src/pages/`：桌面产品页面
- `desktop/src/components/FlowKeys/`：键位映射相关复杂 UI
- `desktop/src-tauri/`：桌面原生桥接
- `server/cmd/yibovibe/main.go`：服务端入口
- `server/internal/`：handler、service、repo、ws 等后端实现
- `docs/`：规格、分析、部署文档

## 协作规则

0. 待办统一记在 `docs/待办.md`，分三块：修复（B-xxx）、优化（O-xxx）、新增（DEV-xxx）。动相关页面或模块前先看一遍，顺手能修的一起修；做完直接删除条目。
1. 修改功能边界前，先对齐 `docs/specs-v2.md`。
2. 需要判断真实入口时，优先看 manifest、router 和实际入口文件，不要猜。
3. 评估项目规模时，区分源码和构建产物；`target/`、`node_modules/` 不代表业务复杂度。
4. 非必要不要扩展 AI 相关范围；当前 AI 能力只收敛在 `FlowProbe`。
5. 删除文件或目录执行下方「删除规则」，仅限已确认路径。
6. **版本管理：各端独立版本号，互不绑定。** 每次修改某一端后，该端版本号按 `R+1` 递增，写入该端对应的版本文件：
   - **桌面端** → `desktop/package.json` 的 `"version"` 字段（唯一来源：`tauri.conf.json` 指向它，界面显示的版本都从这里读；`desktop/src-tauri/Cargo.toml` 的 version 顺手同步即可）
   - **服务端** → `server/cmd/yibovibe/main.go` 的 `const serverVersion` 常量

   未修改的端不做任何版本变更，允许各端版本号存在差异（例如桌面端 0.10.1 时服务端仍为 0.9.9）。
7. 每次结论中，需分别给出本次涉及端的版本号：`服务端`、`桌面端`；未修改的端注明版本号保持不变。

## 删除规则

- 允许删除已确认的构建产物、诊断产物和其它明确无用的中间文件。
- 删除前必须先列出计划删除的具体路径，并得到用户明确确认。
- 未经确认，不要直接删除文件或目录。
- 执行删除时，优先使用明确路径，避免模糊匹配。

## 常用验证

- `cargo check -p yibovibe-core`
- `cargo check -p tauri-app`
- `cd desktop && npm run build`
- 服务端改动后：`cd server && go build ./... && go vet ./...`
