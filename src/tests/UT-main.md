# UT-main：main 模块单元测试

## 1. 基本信息

| 项 | 值 |
|---|---|
| 源文件 | `src/main.rs` |
| 模块路径 | `crate::main` |
| 测试文件 | `src/tests/main.rs` |
| 锚点 | `#[cfg(test)] #[path = "tests/main.rs"] mod tests;` |
| 用例数 | 1 |
| 覆盖项 | `dirs_home`（私有） |
| 未覆盖项 | `main`、`build_router`（见 §7） |

## 2. 被测范围

`main.rs` 为进程入口，负责 CLI 解析、运行目录初始化、建表迁移与服务启动。本文件只覆盖默认 `run_dir` 的路径基座 `dirs_home`；进程启动与路由装配属集成层，不在此测。

## 3. 依赖与环境

- 测试依赖：`std`、`serde_json`（axum 经 `super::*` 静态引用）
- 外部资源：无
- 前置条件：Windows 环境下存在 `USERPROFILE`（或 POSIX 下的 `HOME`）

## 4. 接口清单

| 编号 | 被测项 | 签名 | 可见性 | 对应用例 |
|---|---|---|---|---|
| I-1 | `dirs_home` | `fn() -> PathBuf` | 私有 | `ut_001` |

## 5. 用例明细

### ut_001_dirs_home_prefers_userprofile

- 测试目标：`dirs_home` 优先取 `USERPROFILE`、回退 `HOME`，默认运行目录基座正确，正常路径
- 前置：当前进程环境存在 `USERPROFILE` 或 `HOME`
- 步骤：
    1. 调用 `dirs_home()`
        - 期望：等于 `USERPROFILE`（缺失时 `HOME`）转换的 `PathBuf`
    2. 将结果与 `PathBuf::from(".")` 比较
        - 期望：不相等（本机为 Windows 桌面/CI 环境，二者必有其一）

## 6. 覆盖矩阵

| 被测项 | 行覆盖关注点 | 用例 | 状态 |
|---|---|---|---|
| `dirs_home` | `USERPROFILE` 优先/`HOME` 回退 | `ut_001` | 已覆盖 |
| `main` | 进程入口（绑定端口/建表/迁移） | - | 未覆盖：由集成测试覆盖 |
| `build_router` | 路由表 | - | 未覆盖：由集成测试覆盖 |

## 7. 未覆盖项与风险

- `main()`：进程入口（参数解析、建库、迁移、监听端口），由 `tests/ui/conftest.py`（每用例独立起停服务）与 `.build/release.ps1` 健康检查覆盖。
- `build_router`：需要 `Arc<App>` 全量构造，且 axum `Router` 无内省接口；路由表以集成用例的 API 调用间接全覆盖。
- 风险：若 CI 环境缺少 `USERPROFILE` 与 `HOME`，实现会退回 `"."`，此时 `ut_001` 第二步会失败——该断言按“本机必然存在”的前置成立。

## 8. 运行方式

```bash
cargo test main::tests
cargo test
```