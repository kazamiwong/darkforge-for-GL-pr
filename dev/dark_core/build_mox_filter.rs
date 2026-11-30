//! 本地功能：让提交变化也刷新构建号。
//! 原仓库 build.rs 只保留 `build_mox_filter::watch_git()` 接入点。

pub fn watch_git() {
    println!("cargo:rerun-if-changed=../../.git/HEAD");
    println!("cargo:rerun-if-changed=../../.git/refs");
    println!("cargo:rerun-if-changed=../../.git/packed-refs");
}
