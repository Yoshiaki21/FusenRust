//! 設定と保存場所。
//!
//! - 設定: `~/.config/fusen-rust/settings.json`（Windows は `%APPDATA%\fusen-rust\`）
//! - データ: `~/.local/share/fusen-rust/`（`fusen.db` と `blobs/`）
//!
//! `--profile <名前>` を付けると、別の設定・データで起動する（同じ PC で 2 つ動かして同期を試すため）。

use std::path::{Path, PathBuf};

use anyhow::Context as _;
use serde::{Deserialize, Serialize};

/// 既定のフォント（日本語を正しく表示するため）
#[cfg(not(windows))]
pub const DEFAULT_FONT: &str = "Noto Sans CJK JP";
#[cfg(windows)]
pub const DEFAULT_FONT: &str = "Yu Gothic UI";
/// 新しい付箋の既定のサイズ（論理ピクセル。docs/decisions.md D-005）
pub const DEFAULT_NOTE_WIDTH: f64 = 280.0;
pub const DEFAULT_NOTE_HEIGHT: f64 = 320.0;

/// ユーザーが変えられる設定
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// 同期サーバーの URL（Phase 4 で使う）
    pub server_url: String,
    /// サーバーのトークン（Phase 4 で使う）
    pub token: String,
    /// 端末名（表示用）
    pub device_name: String,
    /// 付箋のフォント
    pub font_family: String,
    /// 1 ファイルの添付の上限（MB）
    pub max_attachment_mb: u64,
    /// ログイン時に自動起動するか
    pub autostart: bool,
    /// スライドショウの `local:別名` で使うフォルダ（この端末だけ。D-021）
    pub slideshow_folders: Vec<FolderAlias>,
    /// スライドショウの `nextcloud:` で使うアカウント（この端末だけ。D-021）
    pub nextcloud: NextcloudAccount,
    /// スライドショウの `nextcloud:別名` で使う Nextcloud のフォルダ（`path` は `/Photos/家族` の形。この端末だけ）
    pub nextcloud_folders: Vec<FolderAlias>,
    /// 付箋を一時的に隠すキー（`Alt+Q` の形。空なら使わない。D-022）
    pub hide_hotkey: String,
}

/// Nextcloud のアカウント（アプリパスワードで接続する。同期のトークンと同じく平文で保存）
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(default)]
pub struct NextcloudAccount {
    /// Nextcloud の URL（例: `https://cloud.example.com`。サブパスに置いたものも可）
    pub url: String,
    pub user: String,
    pub app_password: String,
}

impl NextcloudAccount {
    /// URL・ユーザー名・アプリパスワードがそろっているか
    pub fn is_configured(&self) -> bool {
        !self.url.trim().is_empty() && !self.user.trim().is_empty() && !self.app_password.is_empty()
    }
}

/// Nextcloud のフォルダのパスを `/` で始まり末尾に `/` のない形にする（最上位は `/`）
pub fn normalize_remote_path(path: &str) -> String {
    let parts: Vec<&str> = path.split('/').filter(|s| !s.trim().is_empty()).collect();
    format!("/{}", parts.join("/"))
}

/// スライドショウのフォルダの別名（ローカルは PC のフォルダ、Nextcloud はそのパス）
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FolderAlias {
    pub name: String,
    pub path: String,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            server_url: String::new(),
            token: String::new(),
            device_name: default_device_name(),
            font_family: DEFAULT_FONT.to_string(),
            max_attachment_mb: fusen_core::DEFAULT_MAX_ATTACHMENT_BYTES / 1024 / 1024,
            autostart: false,
            slideshow_folders: Vec::new(),
            nextcloud: NextcloudAccount::default(),
            nextcloud_folders: Vec::new(),
            hide_hotkey: crate::hotkey::DEFAULT_HIDE_HOTKEY.to_string(),
        }
    }
}

impl Settings {
    pub fn max_attachment_bytes(&self) -> u64 {
        self.max_attachment_mb.saturating_mul(1024 * 1024)
    }

    /// スライドショウの `local:` の後ろを、この端末のフォルダにする。
    /// 登録した別名（大文字・小文字は区別しない）を先に探し、なければ絶対パスとして扱う。
    /// どちらでもなければ `None`（この端末では未登録）
    pub fn slideshow_folder(&self, name: &str) -> Option<PathBuf> {
        let name = name.trim();
        if let Some(a) = self
            .slideshow_folders
            .iter()
            .find(|a| a.name.trim().to_lowercase() == name.to_lowercase())
        {
            return Some(PathBuf::from(a.path.trim()));
        }
        let p = Path::new(name);
        p.is_absolute().then(|| p.to_path_buf())
    }

    /// スライドショウの `nextcloud:` の後ろを、Nextcloud のフォルダのパス（`/Photos/家族` の形）にする。
    /// 登録した別名（大文字・小文字は区別しない）を先に探し、なければパスとして扱う。
    /// 戻り値の 2 つ目は別名だったか
    pub fn nextcloud_folder(&self, name: &str) -> (String, bool) {
        let name = name.trim();
        match self
            .nextcloud_folders
            .iter()
            .find(|a| a.name.trim().to_lowercase() == name.to_lowercase())
        {
            Some(a) => (normalize_remote_path(&a.path), true),
            None => (normalize_remote_path(name), false),
        }
    }

    /// 読み込む。なければ既定値。壊れていれば警告して既定値を使う。
    pub fn load(path: &Path) -> Self {
        match std::fs::read_to_string(path) {
            Ok(s) => serde_json::from_str(&s).unwrap_or_else(|e| {
                tracing::warn!("設定ファイルを読めません（既定値を使います）: {e}");
                Self::default()
            }),
            Err(_) => Self::default(),
        }
    }

    pub fn save(&self, path: &Path) -> anyhow::Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let json = serde_json::to_string_pretty(self)?;
        // 書きかけで落ちても壊れないよう、一時ファイルに書いてから置き換える
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, json).with_context(|| format!("書き込めません: {tmp:?}"))?;
        std::fs::rename(&tmp, path)?;
        Ok(())
    }
}

fn default_device_name() -> String {
    std::fs::read_to_string("/etc/hostname")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .or_else(|| std::env::var("COMPUTERNAME").ok())
        .unwrap_or_else(|| "この端末".to_string())
}

/// 保存場所
#[derive(Clone, Debug)]
pub struct AppPaths {
    /// プロファイル名（既定は None）
    pub profile: Option<String>,
    pub data_dir: PathBuf,
    pub settings_file: PathBuf,
}

impl AppPaths {
    pub fn new(profile: Option<String>) -> anyhow::Result<Self> {
        let base = "fusen-rust";
        let sub = match &profile {
            Some(p) => format!("{base}/profiles/{p}"),
            None => base.to_string(),
        };
        let data_dir = dirs::data_dir()
            .context("データディレクトリが分かりません")?
            .join(&sub);
        let settings_file = dirs::config_dir()
            .context("設定ディレクトリが分かりません")?
            .join(&sub)
            .join("settings.json");
        Ok(Self {
            profile,
            data_dir,
            settings_file,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_roundtrip_and_defaults() {
        let dir = tempfile_dir();
        let path = dir.join("settings.json");
        assert_eq!(Settings::load(&path), Settings::default());
        let s = Settings {
            font_family: "IPAexGothic".into(),
            max_attachment_mb: 10,
            ..Default::default()
        };
        s.save(&path).unwrap();
        assert_eq!(Settings::load(&path), s);
        assert_eq!(s.max_attachment_bytes(), 10 * 1024 * 1024);
        // 足りない項目は既定値で補う
        std::fs::write(&path, r#"{"font_family":"X"}"#).unwrap();
        let partial = Settings::load(&path);
        assert_eq!(partial.font_family, "X");
        assert_eq!(partial.max_attachment_mb, 500);
        assert!(partial.slideshow_folders.is_empty());
        assert_eq!(partial.hide_hotkey, "Alt+Q");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn nextcloud_folder_aliases() {
        let s = Settings {
            nextcloud_folders: vec![FolderAlias {
                name: "家族".into(),
                path: "/Photos/家族/".into(),
            }],
            ..Default::default()
        };
        assert_eq!(s.nextcloud_folder(" 家族 "), ("/Photos/家族".into(), true));
        assert_eq!(
            s.nextcloud_folder("/Photos/旅行/"),
            ("/Photos/旅行".into(), false)
        );
        assert_eq!(s.nextcloud_folder("Photos"), ("/Photos".into(), false));
        assert_eq!(s.nextcloud_folder("/"), ("/".into(), false));
    }

    #[test]
    fn slideshow_folder_aliases() {
        let s = Settings {
            slideshow_folders: vec![FolderAlias {
                name: "旅行".into(),
                path: "/home/u/Pictures/旅行".into(),
            }],
            ..Default::default()
        };
        assert_eq!(
            s.slideshow_folder(" 旅行 "),
            Some(PathBuf::from("/home/u/Pictures/旅行"))
        );
        assert_eq!(s.slideshow_folder("家族"), None);
        #[cfg(not(windows))]
        assert_eq!(
            s.slideshow_folder("/tmp/写真"),
            Some(PathBuf::from("/tmp/写真"))
        );
        #[cfg(windows)]
        assert_eq!(
            s.slideshow_folder(r"D:\写真"),
            Some(PathBuf::from(r"D:\写真"))
        );
    }

    fn tempfile_dir() -> PathBuf {
        let d = std::env::temp_dir().join(format!("fusen-settings-test-{}", uuid::Uuid::now_v7()));
        std::fs::create_dir_all(&d).unwrap();
        d
    }
}
