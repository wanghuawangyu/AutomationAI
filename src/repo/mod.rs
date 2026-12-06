// DB 操作层（Repository）：按表拆分，各表 CRUD 与模型定义在独立文件；
// mod.rs 平铺 re-export，使既有调用点 `repo::op_by_id(...)` 无需改动。
pub mod client;
pub mod history;
pub mod job;
pub mod migrate;
pub mod op;
pub mod run;
pub mod utils;
pub mod workflow;
pub mod workspace;

pub use client::*;
pub use history::*;
pub use job::*;
pub use migrate::*;
pub use op::*;
pub use run::*;
pub use utils::{q_map, stx, txt};
pub use workflow::*;
pub use workspace::*;

#[cfg(test)]
#[path = "../tests/repo/mod.rs"]
mod tests;
