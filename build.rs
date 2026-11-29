// 链接 Windows 系统自带 winsqlite3.dll：本地预生成导入库 libsqlite3.dll.a（由 gendef+dlltool 从 winsqlite3.dll 生成），
// 运行时加载 winsqlite3.dll（System32，Win10+ 内置），避免 bundled 模式的 C 编译依赖 gcc。
fn main() {
    let dir = std::env::var("CARGO_MANIFEST_DIR").unwrap();
    println!("cargo:rustc-link-search=native={}/winsqlite3", dir);
    // 运行期仍解析 winsqlite3.dll（.def 的 LIBRARY 名）；拷贝一份到 out 目录旁以防部分加载器按名搜索失败
    println!("cargo:rustc-link-lib=dylib=sqlite3");
}
