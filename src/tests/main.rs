//! src/main.rs 的单元测试。文档：src/tests/UT-main.md
//!
//! main() 为进程入口（CLI 解析 + 服务启动），属集成层（tests/ui/ conftest 起停服务）。
//! 此处仅覆盖 dirs_home 的纯路径推导：默认 run_dir = %USERPROFILE%\.ai-automation 的基座。
//! build_router 需要 Arc<App> 全量构造且 axum Router 无内省接口，不在单测范围（见 §7）。

use super::*;

/// UT-main-001: dirs_home 优先 USERPROFILE，回退 HOME；在 Windows 环境下两者必有其一
#[test]
fn ut_001_dirs_home_prefers_userprofile() {
    let got = dirs_home();
    let expected = std::env::var("USERPROFILE")
        .or_else(|_| std::env::var("HOME"))
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from("."));
    assert_eq!(got, expected, "与实现口径一致：USERPROFILE 优先");
    assert_ne!(
        got,
        PathBuf::from("."),
        "本机（Windows CI/桌面环境）USERPROFILE 必然存在"
    );
}
