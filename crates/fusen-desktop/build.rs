//! Windows 版の実行ファイルにアイコン（icon/icon.ico）を埋め込む。
//!
//! リソース ID 1 のアイコンは、エクスプローラーの表示・gpui のウィンドウ（`load_icon`）・
//! トレイ（`platform/windows.rs`）が共通で使う。Linux 版の実行ファイルには埋め込まない
//! （ELF にはアイコンの仕組みがない。KDE 用は `platform/linux_kde.rs` が扱う）。

fn main() {
    println!("cargo:rerun-if-changed=../../icon/icon.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        #[cfg(windows)]
        {
            let mut res = winresource::WindowsResource::new();
            res.set_icon("../../icon/icon.ico");
            res.set("FileDescription", "FusenRust");
            res.set("ProductName", "FusenRust");
            if let Err(e) = res.compile() {
                panic!("アイコンの埋め込みに失敗しました: {e}");
            }
        }
    }
}
