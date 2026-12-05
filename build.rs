// 链接 Windows 系统自带 winsqlite3.dll：本地预生成导入库 libsqlite3.dll.a（由 gendef+dlltool 从 winsqlite3.dll 生成），
// 运行时加载 winsqlite3.dll（System32，Win10+ 内置），避免 bundled 模式的 C 编译依赖 gcc。
//
// 另外把工程根下的 resource/ui/ 同步到编译产物目录（exe 同级，目录名为 .automation/ui），使
// `target\release\ai-automation.exe` 与部署目录一样自带页面：程序默认静态目录 = exe 同级的 .automation/ui。
use std::path::Path;

fn copy_ui(src: &Path, dst: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dst)?;
    for entry in std::fs::read_dir(src)? {
        let entry = entry?;
        let from = entry.path();
        let to = dst.join(entry.file_name());
        if from.is_dir() {
            copy_ui(&from, &to)?;
        } else {
            let need = match (std::fs::metadata(&from), std::fs::metadata(&to)) {
                (Ok(s), Ok(d)) => {
                    s.len() != d.len()
                        || s.modified().ok().zip(d.modified().ok()).map_or(true, |(a, b)| a > b)
                }
                _ => true,
            };
            if need {
                std::fs::copy(&from, &to)?;
            }
        }
    }
    Ok(())
}

fn main() {
    let dir = std::env::var("CARGO_MANIFEST_DIR").unwrap();
    println!("cargo:rustc-link-search=native={}/winsqlite3", dir);
    // 运行期仍解析 winsqlite3.dll（.def 的 LIBRARY 名）；拷贝一份到 out 目录旁以防部分加载器按名搜索失败
    println!("cargo:rustc-link-lib=dylib=sqlite3");

    // ui/ 变更时重跑本脚本；OUT_DIR = <target>/<profile>/build/<pkg>-<hash>/out，向上 3 层即 <profile> 目录
    println!("cargo:rerun-if-changed=resource/ui");
    println!("cargo:rerun-if-changed=resource/scripts");
    let ui = Path::new(&dir).join("resource").join("ui");
    if let Ok(out) = std::env::var("OUT_DIR") {
        if let Some(profile) = Path::new(&out).ancestors().nth(3) {
            if let Err(e) = copy_ui(&ui, &profile.join(".automation").join("ui")) {
                println!("cargo:warning=同步 resource/ui 到编译产物目录（.automation/ui）失败: {e}");
            }
        }
    }
}
