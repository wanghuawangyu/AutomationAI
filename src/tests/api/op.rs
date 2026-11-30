//! src/api/op.rs 的单元测试。文档：src/tests/api/UT-op.md
//!
//! op CRUD/execute 处理器依赖 Arc<App> 与 DB；共享纯函数已移入 utils（见 UT-api/utils.md），由 test_op.py/test_exec.py 覆盖。
//!
//! 本文件保留模块骨架以满足「每源文件一份测试文件」契约；用例数为 0。

#[allow(unused_imports)]
use super::*;
