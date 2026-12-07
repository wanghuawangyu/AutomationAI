// 编译期嵌入 resource/ 下的静态资源（UI、包装脚本、schema），替代 build.rs 拷贝。
use rust_embed::RustEmbed;

#[derive(RustEmbed)]
#[folder = "resource/"]
pub struct Assets;
