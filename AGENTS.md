# AGENTS.md - ai-automation 项目规范

本文件只补充**本项目特有**的工程事实与约束。需求归档、换行符、函数长度、Git 授权与推送等通用规则以全局规范 `~/.dsh/AGENTS.md` 为准；两者冲突时以全局规范为准。

## 1. 项目是什么

单机运行的 AI 自动化编排 daemon：Rust + axum 提供 HTTP API 与静态页面，SQLite 存配置与运行历史，进程内调度器按 cron 触发 Job，Executor 调用本地 CLI（bash / python / powershell / prompt 类客户端）执行 OP。

- 仓库根即 Cargo 工程，二进制名 `ai-automation`，`edition = 2021`。
- 无前端构建链（无 npm / 无打包器）：页面是 `resource/ui/` 下的静态 HTML + 原生 JS，改完刷新即可，不要引入构建步骤。
- 交付物是**单二进制 + 自带资源**：UI 与包装脚本在编译期嵌入，启动时还原到 exe 同级 `.automation/`。

## 2. 目录规划

### 2.1 开发目录（仓库）

```text
workflow\                # 仓库根 = Cargo 工程根，源码与资源都在这里
├── Cargo.toml / Cargo.lock
├── build.rs                        # 链接 winsqlite3；编译期把 resource/ui 同步到产物 .automation/ui
├── src\                            # 后端源码：main / engine / executor / api / repo / io / scripts / settings / util
├── resource\                       # 唯一内嵌资源源，运行时不再读仓库
│   ├── schema.sql                  # 建表脚本，include_str! 进二进制
│   ├── scripts\                    # 包装脚本 run.bash / run.py / run.ps1 / run.prompt.*，启动时还原
│   └── ui\                         # 静态页面与共享 js/css，--static 可指向这里做开发调试
├── tests\                          # 集成用例文档与 fixtures；tests/ui 为 Playwright 用例
├── docs\                           # 需求归档（YYYYMM/YYYYMMDD-HHMM_简称）与 SUMMARY.md 索引
├── winsqlite3\                     # winsqlite3.dll 的 .def 与导入库，供链接使用
├── .build\                         # 工程脚本目录
│   ├── release.ps1                 # 发布脚本：停旧实例 → release 编译 → 部署 → 重启 → 健康检查
│   └── normalize_eol.py            # 换行符批量校验/修正，默认处理仓库根
```

编译产物**不在仓库内**（本机 `CARGO_TARGET_DIR=D:\cargo_target`）：

```text
<CARGO_TARGET_DIR>\debug|release\
├── ai-automation.exe
└── .automation\ui\                 # build.rs 从 resource/ui 同步而来，仅用于本地起服务
```

改页面只改 `resource/ui/`，不要改产物目录下的副本；也不要恢复仓库根的 `ui/` 目录。

### 2.2 部署目录

发布由 `.build\release.ps1` 完成，目标是固定路径 `C:\develop\ai-automation`：

```text
C:\develop\ai-automation\
├── ai-automation.exe               # 主程序；替换时旧版备份为 ai-automation.exe.bak
├── .automation\
│   ├── ui\                         # 页面，发布时整目录替换
│   └── scripts\                    # 包装脚本，每次启动由二进制内嵌内容还原（手改会被覆盖）
└── service.log                     # 启动日志；脚本以 --static .automation\ui 启动
```

- 启动方式为「以部署目录为工作目录、默认配置启动」，即不带 `-c` / `--port`，端口 7878，运行目录取默认值。
- 部署目录里不再保留历史目录名 `.automation-ui\`、`ui\`，发布脚本会主动清理。

### 2.3 运行目录（runDir）

`-c` 指定，默认 `%USERPROFILE%\.ai-automation`；与部署目录分离，升级程序不影响数据：

```text
<runDir>\
├── ai-automation.json              # 配置唯一事实来源（只读项由 runDir 推导，不落盘）
├── data\data.db                    # SQLite 数据库
├── logs\                           # 程序日志
├── workspaces\                     # 各 Job / OP 的执行工作区
└── .ai_auto_result-<executionId>\  # 单次执行临时结果，启动时清理残留
```

接口返回的 `runDir` / `db_path` / `workspace_root` 均为已展开的绝对路径，前端直接展示，不得自行拼接。
