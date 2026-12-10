// DB 操作层（Repository）：按表拆分，各表 CRUD 与模型定义在独立文件；
// mod.rs 平铺 re-export，使既有调用点 `repo::op_by_id(...)` 无需改动。
pub mod client;
pub mod event;
pub mod history;
pub mod job;
pub mod migrate;
pub mod op;
pub mod query;
pub mod retention;
pub mod run;
pub mod utils;
pub mod workflow;
pub mod workspace;

pub use client::*;
pub use event::*;
pub use history::*;
pub use job::*;
pub use migrate::*;
pub use op::*;
pub use query::*;
pub use retention::*;
pub use run::*;
pub use utils::{q_map, stx, txt};
pub use workflow::*;
pub use workspace::*;

/// 删除操作统一错误：引用检查下沉到 repo，任何调用方都不能绕过
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DeleteError {
    NotFound,
    /// 已格式化的引用方描述，例如 `Workflow「审批流」、Job「每日构建」`
    Referenced(String),
    Db(String),
}

#[cfg(test)]
#[path = "../tests/repo/mod.rs"]
mod tests;
