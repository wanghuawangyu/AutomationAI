//! src/api/mod.rs 的单元测试。文档：src/tests/api/UT-mod.md
//!
//! mod.rs 仅做模块声明、Resp 类型别名与路由表装配，无可直接测试逻辑；
//! 路由正确性由 tests/ui/ 集成用例逐端点调用间接覆盖。
//!
//! 本文件保留模块骨架以满足「每源文件一份测试文件」契约；用例数为 0。

#[allow(unused_imports)]
use super::*;
