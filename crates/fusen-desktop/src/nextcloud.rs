//! スライドショウの `nextcloud:/パス`（D-021）。自前の Nextcloud のフォルダの画像を取る。
//!
//! - 一覧: WebDAV の PROPFIND（Depth: 1）。サブフォルダは読まない。画像だけを選ぶ
//! - 画像: プレビュー API（`/index.php/core/preview`）で枠の大きさに縮小したものを取る
//!   （通信量が減り、HEIC などもサーバーで変換される）。取れなければファイルそのものを取る
//! - 取ったものは `<データ>/slideshow-cache/` に etag ごとに保存し、上限を超えたら古い順に消す
//! - 一覧も保存しておき、つながらないときは前回の一覧とキャッシュで表示する
//! - 接続はアプリパスワードの Basic 認証。通信は専用スレッドの tokio で行う
//!   （reqwest が tokio を必要とするため。同期と同じ作り。D-010）

use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use async_channel::{Receiver, Sender};
use reqwest::{Method, StatusCode, Url};
use serde::{Deserialize, Serialize};

use crate::settings::NextcloudAccount;

/// キャッシュの上限。超えたら使った時刻の古い順に消す
pub const CACHE_LIMIT_BYTES: u64 = 500 * 1024 * 1024;
/// 元のファイルを取るときの上限（大きすぎるものは表示しない）
const MAX_DOWNLOAD_BYTES: u64 = 200 * 1024 * 1024;

const PROPFIND_BODY: &str = r#"<?xml version="1.0" encoding="utf-8"?>
<d:propfind xmlns:d="DAV:" xmlns:oc="http://owncloud.org/ns">
  <d:prop><d:resourcetype/><d:getetag/><d:getcontenttype/><oc:fileid/></d:prop>
</d:propfind>"#;

/// フォルダの中の画像 1 つ
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemoteFile {
    /// サーバーが返したパス（パーセントエンコードのまま。ファイルを取るときに使う）
    pub href: String,
    /// ファイル名（デコード済み。順番と「続きから」に使う）
    pub name: String,
    pub etag: String,
    /// プレビュー API で使う。返さないサーバーではファイルそのものを取る
    pub file_id: Option<u64>,
    pub mime: String,
}

/// フォルダの一覧
#[derive(Debug)]
pub struct Listing {
    pub files: Vec<RemoteFile>,
    /// つながらず、前回の一覧を使ったときの理由
    pub offline: Option<String>,
}

/// 取った画像（キャッシュのファイル）
#[derive(Debug)]
pub struct Fetched {
    pub path: PathBuf,
    /// JXL のファイルそのもの（image クレートではなく jxl-oxide で読む）
    pub is_jxl: bool,
}

/// 通信の失敗。`offline` はつながらない・サーバーの不調（前回の一覧を使ってよい）。
/// そうでないもの（認証の失敗・フォルダがない）は前回の一覧を使わない
#[derive(Debug)]
struct NcError {
    message: String,
    offline: bool,
}

impl NcError {
    fn offline(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            offline: true,
        }
    }
    fn refused(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            offline: false,
        }
    }
}

type Reply<T> = Sender<Result<T, String>>;

enum Command {
    List(NextcloudAccount, String, Reply<Listing>),
    Fetch(NextcloudAccount, RemoteFile, (u32, u32), Reply<Fetched>),
    Check(NextcloudAccount, Reply<()>),
    Folders(NextcloudAccount, String, Reply<Vec<String>>),
}

/// Nextcloud の通信への窓口（gpui 側が持つ）
#[derive(Clone)]
pub struct NextcloudService {
    tx: Sender<Command>,
}

impl NextcloudService {
    /// 通信のスレッドを始める。`data_dir` の下にキャッシュを置く
    pub fn start(data_dir: &Path) -> Self {
        let (tx, rx) = async_channel::unbounded();
        let cache = data_dir.join("slideshow-cache");
        let spawned = std::thread::Builder::new()
            .name("fusen-nextcloud".into())
            .spawn(move || {
                let rt = match tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                {
                    Ok(rt) => rt,
                    Err(e) => {
                        tracing::error!("Nextcloud の通信の実行環境を作れません: {e}");
                        return;
                    }
                };
                rt.block_on(run(rx, cache));
            });
        if let Err(e) = spawned {
            tracing::error!("Nextcloud の通信のスレッドを作れません: {e}");
        }
        Self { tx }
    }

    /// フォルダの画像の一覧を取る（`path` は `/Photos/家族` の形）
    pub fn list(
        &self,
        account: NextcloudAccount,
        path: String,
    ) -> Receiver<Result<Listing, String>> {
        self.request(|tx| Command::List(account, path, tx))
    }

    /// 画像を `size`（物理ピクセルの枠）に収まる大きさで取る。キャッシュにあればそれを使う
    pub fn fetch(
        &self,
        account: NextcloudAccount,
        file: RemoteFile,
        size: (u32, u32),
    ) -> Receiver<Result<Fetched, String>> {
        self.request(|tx| Command::Fetch(account, file, size, tx))
    }

    /// 接続を確かめる（管理画面の「接続を確認」）
    pub fn check(&self, account: NextcloudAccount) -> Receiver<Result<(), String>> {
        self.request(|tx| Command::Check(account, tx))
    }

    /// フォルダの中のサブフォルダの名前を取る（管理画面でフォルダを選ぶとき）
    pub fn folders(
        &self,
        account: NextcloudAccount,
        path: String,
    ) -> Receiver<Result<Vec<String>, String>> {
        self.request(|tx| Command::Folders(account, path, tx))
    }

    fn request<T>(&self, make: impl FnOnce(Reply<T>) -> Command) -> Receiver<Result<T, String>> {
        let (tx, rx) = async_channel::bounded(1);
        if self.tx.try_send(make(tx.clone())).is_err() {
            let _ = tx.try_send(Err("Nextcloud の通信が動いていません".into()));
        }
        rx
    }
}

async fn run(rx: Receiver<Command>, cache: PathBuf) {
    let client = match reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(10))
        .read_timeout(Duration::from_secs(60))
        .user_agent(concat!("fusen-desktop/", env!("CARGO_PKG_VERSION")))
        .build()
    {
        Ok(c) => c,
        Err(e) => {
            tracing::error!("Nextcloud の通信の準備ができません: {e}");
            return;
        }
    };
    let worker = Arc::new(Worker { client, cache });
    while let Ok(cmd) = rx.recv().await {
        let w = worker.clone();
        // 一覧と画像の取得を並行して進める（遅いものに待たされないように）
        tokio::spawn(async move {
            match cmd {
                Command::List(account, path, reply) => {
                    let _ = reply.send(w.list(&account, &path).await).await;
                }
                Command::Fetch(account, file, size, reply) => {
                    let r = w.fetch(&account, &file, size).await;
                    let _ = reply.send(r.map_err(|e| e.message)).await;
                }
                Command::Folders(account, path, reply) => {
                    let r = match w.propfind(&account, &path, "1").await {
                        Ok(body) => parse_subfolders(&body),
                        Err(e) => Err(e.message),
                    };
                    let _ = reply.send(r).await;
                }
                Command::Check(account, reply) => {
                    let r = w.propfind(&account, "/", "0").await.map(|_| ());
                    let _ = reply.send(r.map_err(|e| e.message)).await;
                }
            }
        });
    }
}

struct Worker {
    client: reqwest::Client,
    cache: PathBuf,
}

impl Worker {
    async fn list(&self, account: &NextcloudAccount, path: &str) -> Result<Listing, String> {
        let saved = self.cache.join("lists").join(format!(
            "{:016x}.json",
            hash_of(&(account.url.trim(), account.user.trim(), path))
        ));
        match self.propfind(account, path, "1").await {
            Ok(body) => {
                let files: Vec<RemoteFile> = parse_propfind(&body)?
                    .into_iter()
                    .filter(|f| is_remote_image(&f.mime, &f.name))
                    .collect();
                if let Err(e) = save_json(&saved, &files) {
                    tracing::warn!("Nextcloud の一覧を保存できません: {e}");
                }
                Ok(Listing {
                    files,
                    offline: None,
                })
            }
            Err(e) if e.offline => {
                let files = std::fs::read(&saved)
                    .ok()
                    .and_then(|b| serde_json::from_slice::<Vec<RemoteFile>>(&b).ok());
                match files {
                    Some(files) => Ok(Listing {
                        files,
                        offline: Some(e.message),
                    }),
                    None => Err(e.message),
                }
            }
            Err(e) => Err(e.message),
        }
    }

    /// PROPFIND を送り、応答の XML を返す
    async fn propfind(
        &self,
        account: &NextcloudAccount,
        path: &str,
        depth: &str,
    ) -> Result<String, NcError> {
        let url = folder_url(account, path).map_err(NcError::refused)?;
        let method =
            Method::from_bytes(b"PROPFIND").map_err(|e| NcError::refused(e.to_string()))?;
        let resp = self
            .client
            .request(method, url)
            .basic_auth(account.user.trim(), Some(&account.app_password))
            .header("Depth", depth)
            .header(
                reqwest::header::CONTENT_TYPE,
                "application/xml; charset=utf-8",
            )
            .body(PROPFIND_BODY)
            .timeout(Duration::from_secs(60))
            .send()
            .await
            .map_err(|e| NcError::offline(net_error(e)))?;
        match resp.status() {
            StatusCode::MULTI_STATUS => {}
            s => return Err(status_error(s, "フォルダが見つかりません")),
        }
        resp.text()
            .await
            .map_err(|e| NcError::offline(format!("一覧を受け取れません: {}", e.without_url())))
    }

    async fn fetch(
        &self,
        account: &NextcloudAccount,
        file: &RemoteFile,
        (w, h): (u32, u32),
    ) -> Result<Fetched, NcError> {
        let stem = format!(
            "{:016x}-{:016x}",
            hash_of(&(account.url.trim(), account.user.trim(), &file.href)),
            hash_of(&file.etag)
        );
        let preview = self.cache.join(format!("{stem}-{w}x{h}"));
        let full = self.cache.join(format!("{stem}-full"));
        let is_jxl = file.mime == "image/jxl" || file.name.to_lowercase().ends_with(".jxl");
        if preview.is_file() {
            touch(&preview);
            return Ok(Fetched {
                path: preview,
                is_jxl: false,
            });
        }
        if full.is_file() {
            touch(&full);
            return Ok(Fetched { path: full, is_jxl });
        }
        if let Some(id) = file.file_id {
            match self.get_preview(account, id, (w, h)).await {
                Ok(bytes) => {
                    self.store(&preview, &bytes).await?;
                    return Ok(Fetched {
                        path: preview,
                        is_jxl: false,
                    });
                }
                Err(e) if e.offline => return Err(e),
                // プレビューを作れない形式・プレビューが無効なサーバー: ファイルそのものを取る
                Err(e) => tracing::debug!("プレビューを取れません（{}）: {}", file.name, e.message),
            }
        }
        let bytes = self.get_file(account, file).await?;
        self.store(&full, &bytes).await?;
        Ok(Fetched { path: full, is_jxl })
    }

    async fn get_preview(
        &self,
        account: &NextcloudAccount,
        file_id: u64,
        (w, h): (u32, u32),
    ) -> Result<Vec<u8>, NcError> {
        let mut url = base_url(&account.url)
            .and_then(|b| b.join("index.php/core/preview").map_err(|e| e.to_string()))
            .map_err(NcError::refused)?;
        url.query_pairs_mut()
            .append_pair("fileId", &file_id.to_string())
            .append_pair("x", &w.to_string())
            .append_pair("y", &h.to_string())
            .append_pair("a", "1")
            .append_pair("forceIcon", "0");
        self.get_image(account, url).await
    }

    async fn get_file(
        &self,
        account: &NextcloudAccount,
        file: &RemoteFile,
    ) -> Result<Vec<u8>, NcError> {
        let url = base_url(&account.url)
            .and_then(|b| b.join(&file.href).map_err(|e| e.to_string()))
            .map_err(NcError::refused)?;
        self.get_image(account, url).await
    }

    /// GET して画像を受け取る。画像でない応答（ログイン画面など）は失敗にする
    async fn get_image(&self, account: &NextcloudAccount, url: Url) -> Result<Vec<u8>, NcError> {
        let resp = self
            .client
            .get(url)
            .basic_auth(account.user.trim(), Some(&account.app_password))
            .send()
            .await
            .map_err(|e| NcError::offline(net_error(e)))?;
        if resp.status() != StatusCode::OK {
            return Err(status_error(resp.status(), "画像が見つかりません"));
        }
        let is_image = resp
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .is_some_and(|v| v.starts_with("image/") || v.starts_with("application/octet-stream"));
        if !is_image {
            return Err(NcError::refused("画像ではない応答です"));
        }
        if resp
            .content_length()
            .is_some_and(|n| n > MAX_DOWNLOAD_BYTES)
        {
            return Err(NcError::refused("画像が大きすぎます"));
        }
        let bytes = resp
            .bytes()
            .await
            .map_err(|e| NcError::offline(format!("画像を受け取れません: {}", e.without_url())))?;
        Ok(bytes.to_vec())
    }

    /// キャッシュに保存する（書きかけを読まないよう、一時ファイルに書いてから名前を変える）。
    /// 上限を超えたら古いものを消す
    async fn store(&self, path: &Path, bytes: &[u8]) -> Result<(), NcError> {
        let cache = self.cache.clone();
        let path = path.to_path_buf();
        let bytes = bytes.to_vec();
        tokio::task::spawn_blocking(move || -> std::io::Result<()> {
            std::fs::create_dir_all(&cache)?;
            let nanos = SystemTime::now()
                .duration_since(SystemTime::UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos());
            let tmp = path.with_extension(format!("{nanos}.tmp"));
            std::fs::write(&tmp, &bytes)?;
            std::fs::rename(&tmp, &path)?;
            prune_cache(&cache, CACHE_LIMIT_BYTES);
            Ok(())
        })
        .await
        .map_err(|e| NcError::refused(e.to_string()))?
        .map_err(|e| NcError::refused(format!("キャッシュに保存できません: {e}")))
    }
}

/// 通信の失敗を、利用者に見せる理由にする（reqwest の文言は「error sending request」だけで分かりにくい）
fn net_error(e: reqwest::Error) -> String {
    if e.is_timeout() {
        return "Nextcloud から応答がありません（時間切れ）".into();
    }
    if e.is_connect() {
        return "Nextcloud につながりません（URL・ネットワークを確かめてください）".into();
    }
    // 元の原因（証明書の誤りなど）をたどって添える
    let mut causes = Vec::new();
    let mut source = std::error::Error::source(&e);
    while let Some(s) = source {
        causes.push(s.to_string());
        source = s.source();
    }
    let mut why = e.without_url().to_string();
    for c in causes {
        why = format!("{why}: {c}");
    }
    format!("Nextcloud と通信できません（{why}）")
}

/// HTTP の状態を、利用者に見せる理由にする
fn status_error(status: StatusCode, not_found: &str) -> NcError {
    match status {
        StatusCode::UNAUTHORIZED => {
            NcError::refused("ユーザー名かアプリパスワードが違います（401）")
        }
        StatusCode::FORBIDDEN => NcError::refused("このフォルダは読めません（403）"),
        StatusCode::NOT_FOUND => NcError::refused(format!("{not_found}（404）")),
        s if s.is_server_error() => NcError::offline(format!("サーバーの不調です（{s}）")),
        s => NcError::refused(format!("サーバーが {s} を返しました")),
    }
}

/// 設定の URL を、末尾が `/` の URL にする（`https://` がなければ足す）
pub fn base_url(url: &str) -> Result<Url, String> {
    let url = url.trim();
    if url.is_empty() {
        return Err("Nextcloud の URL が空です".into());
    }
    let with_scheme = if url.contains("://") {
        url.to_string()
    } else {
        format!("https://{url}")
    };
    let with_slash = format!("{}/", with_scheme.trim_end_matches('/'));
    Url::parse(&with_slash).map_err(|e| format!("Nextcloud の URL が正しくありません: {e}"))
}

/// フォルダの WebDAV の URL（`<base>remote.php/dav/files/<ユーザー>/<パス>/`）
pub fn folder_url(account: &NextcloudAccount, path: &str) -> Result<Url, String> {
    let mut rel = format!(
        "remote.php/dav/files/{}/",
        encode_segment(account.user.trim())
    );
    for seg in path.split('/').filter(|s| !s.is_empty()) {
        rel.push_str(&encode_segment(seg));
        rel.push('/');
    }
    base_url(&account.url)?
        .join(&rel)
        .map_err(|e| format!("Nextcloud の URL を作れません: {e}"))
}

/// パスの 1 区切りをパーセントエンコードする（英数字と `-._~` 以外）
fn encode_segment(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// パーセントエンコードを戻す（UTF-8 でないものは置き換える）
fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && let Some(hex) = s.get(i + 1..i + 3)
            && let Ok(v) = u8::from_str_radix(hex, 16)
        {
            out.push(v);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// スライドショウに使う画像か。プレビューで変換できる形式（HEIC など）も含める。SVG は除く
fn is_remote_image(mime: &str, name: &str) -> bool {
    if mime.starts_with("image/") {
        return mime != "image/svg+xml";
    }
    crate::slideshow::slide_mime_for(Path::new(name)).is_some()
}

/// PROPFIND の応答から、フォルダ以外の項目を取り出す
pub fn parse_propfind(xml: &str) -> Result<Vec<RemoteFile>, String> {
    Ok(parse_entries(xml)?
        .into_iter()
        .filter_map(|(f, dir)| (!dir).then_some(f))
        .collect())
}

/// PROPFIND（Depth: 1）の応答から、サブフォルダの名前を取り出す（最初の項目は読んだフォルダ自身なので除く）
pub fn parse_subfolders(xml: &str) -> Result<Vec<String>, String> {
    let mut names: Vec<String> = parse_entries(xml)?
        .into_iter()
        .skip(1)
        .filter_map(|(f, dir)| dir.then_some(f.name))
        .collect();
    names.sort_by(|a, b| fusen_core::slideshow::natural_cmp(a, b));
    Ok(names)
}

/// PROPFIND の応答の項目を順に取り出す。2 つ目はフォルダか（名前空間の接頭辞はサーバーで違うので見ない）
fn parse_entries(xml: &str) -> Result<Vec<(RemoteFile, bool)>, String> {
    use quick_xml::events::Event;

    #[derive(Default)]
    struct Entry {
        href: String,
        etag: String,
        mime: String,
        file_id: String,
        collection: bool,
    }
    #[derive(Clone, Copy)]
    enum Field {
        Href,
        Etag,
        Mime,
        FileId,
    }

    let mut reader = quick_xml::Reader::from_str(xml);
    let mut out = Vec::new();
    let mut entry: Option<Entry> = None;
    let mut field: Option<Field> = None;
    let push = |entry: &mut Option<Entry>, field: Option<Field>, text: &str| {
        if let (Some(e), Some(f)) = (entry.as_mut(), field) {
            match f {
                Field::Href => e.href.push_str(text),
                Field::Etag => e.etag.push_str(text),
                Field::Mime => e.mime.push_str(text),
                Field::FileId => e.file_id.push_str(text),
            }
        }
    };
    loop {
        match reader.read_event() {
            Err(e) => return Err(format!("一覧を読めません: {e}")),
            Ok(Event::Eof) => break,
            Ok(Event::Start(e)) => match e.local_name().as_ref() {
                b"response" => entry = Some(Entry::default()),
                b"href" => field = Some(Field::Href),
                b"getetag" => field = Some(Field::Etag),
                b"getcontenttype" => field = Some(Field::Mime),
                b"fileid" => field = Some(Field::FileId),
                b"collection" => {
                    if let Some(en) = entry.as_mut() {
                        en.collection = true;
                    }
                }
                _ => {}
            },
            Ok(Event::Empty(e)) => {
                if e.local_name().as_ref() == b"collection"
                    && let Some(en) = entry.as_mut()
                {
                    en.collection = true;
                }
            }
            Ok(Event::End(e)) => match e.local_name().as_ref() {
                b"response" => {
                    if let Some(en) = entry.take() {
                        let href = en.href.trim().to_string();
                        let name = href
                            .rsplit('/')
                            .find(|s| !s.is_empty())
                            .map(percent_decode)
                            .unwrap_or_default();
                        if name.is_empty() {
                            continue;
                        }
                        let mime = en
                            .mime
                            .split(';')
                            .next()
                            .unwrap_or_default()
                            .trim()
                            .to_ascii_lowercase();
                        out.push((
                            RemoteFile {
                                href,
                                name,
                                etag: en.etag.trim().trim_matches('"').to_string(),
                                file_id: en.file_id.trim().parse().ok(),
                                mime,
                            },
                            en.collection,
                        ));
                    }
                }
                b"href" | b"getetag" | b"getcontenttype" | b"fileid" => field = None,
                _ => {}
            },
            Ok(Event::Text(t)) => {
                let text = t.decode().map_err(|e| format!("一覧を読めません: {e}"))?;
                push(&mut entry, field, &text);
            }
            Ok(Event::GeneralRef(r)) => {
                // `&quot;` など（etag は引用符を含むことが多い）
                let text = if r.is_char_ref() {
                    r.resolve_char_ref()
                        .ok()
                        .flatten()
                        .map(|c| c.to_string())
                        .unwrap_or_default()
                } else {
                    let name = r.decode().map_err(|e| format!("一覧を読めません: {e}"))?;
                    quick_xml::escape::resolve_predefined_entity(&name)
                        .unwrap_or_default()
                        .to_string()
                };
                push(&mut entry, field, &text);
            }
            Ok(_) => {}
        }
    }
    Ok(out)
}

/// 実行するたびに変わらないハッシュ（キャッシュのファイル名に使う）
pub fn hash_of(v: &impl Hash) -> u64 {
    let mut h = DefaultHasher::new();
    v.hash(&mut h);
    h.finish()
}

fn save_json(path: &Path, files: &[RemoteFile]) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let json = serde_json::to_vec(files).map_err(std::io::Error::other)?;
    std::fs::write(path, json)
}

/// 使った時刻を更新する（キャッシュを古い順に消すときに、よく使うものを残すため）
fn touch(path: &Path) {
    if let Ok(f) = std::fs::File::options().append(true).open(path) {
        let _ = f.set_modified(SystemTime::now());
    }
}

/// キャッシュが `limit` を超えたら、使った時刻の古い順に 9 割まで消す（一覧のフォルダは除く）
fn prune_cache(dir: &Path, limit: u64) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut files: Vec<(SystemTime, u64, PathBuf)> = entries
        .filter_map(Result::ok)
        .filter_map(|e| {
            let meta = e.metadata().ok()?;
            meta.is_file().then(|| {
                (
                    meta.modified().unwrap_or(SystemTime::UNIX_EPOCH),
                    meta.len(),
                    e.path(),
                )
            })
        })
        .collect();
    let mut total: u64 = files.iter().map(|f| f.1).sum();
    if total <= limit {
        return;
    }
    files.sort_by_key(|f| f.0);
    for (_, len, path) in files {
        if total <= limit / 10 * 9 {
            break;
        }
        if std::fs::remove_file(&path).is_ok() {
            total = total.saturating_sub(len);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        NextcloudAccount, base_url, folder_url, parse_propfind, parse_subfolders, percent_decode,
        prune_cache,
    };

    const SAMPLE: &str = r#"<?xml version="1.0"?>
<d:multistatus xmlns:d="DAV:" xmlns:s="http://sabredav.org/ns" xmlns:oc="http://owncloud.org/ns" xmlns:nc="http://nextcloud.org/ns">
 <d:response>
  <d:href>/nc/remote.php/dav/files/me/Photos/%e5%ae%b6%e6%97%8f/</d:href>
  <d:propstat><d:prop><d:resourcetype><d:collection/></d:resourcetype><d:getetag>&quot;6a1&quot;</d:getetag><oc:fileid>10</oc:fileid></d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat>
  <d:propstat><d:prop><d:getcontenttype/></d:prop><d:status>HTTP/1.1 404 Not Found</d:status></d:propstat>
 </d:response>
 <d:response>
  <d:href>/nc/remote.php/dav/files/me/Photos/%e5%ae%b6%e6%97%8f/%e5%86%99%e7%9c%9f%201.jpg</d:href>
  <d:propstat><d:prop><d:resourcetype/><d:getetag>&quot;abc&quot;</d:getetag><d:getcontenttype>image/jpeg</d:getcontenttype><oc:fileid>11</oc:fileid></d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat>
 </d:response>
 <d:response>
  <d:href>/nc/remote.php/dav/files/me/Photos/%e5%ae%b6%e6%97%8f/sub/</d:href>
  <d:propstat><d:prop><d:resourcetype><d:collection/></d:resourcetype></d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat>
 </d:response>
 <d:response>
  <d:href>/nc/remote.php/dav/files/me/Photos/%e5%ae%b6%e6%97%8f/a&amp;b.HEIC</d:href>
  <d:propstat><d:prop><d:resourcetype/><d:getetag>"x"</d:getetag><d:getcontenttype>image/heic; charset=binary</d:getcontenttype></d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat>
 </d:response>
</d:multistatus>"#;

    #[test]
    fn parses_propfind_response() {
        let files = parse_propfind(SAMPLE).expect("parse");
        assert_eq!(files.len(), 2, "{files:?}");
        assert_eq!(files[0].name, "写真 1.jpg");
        assert_eq!(files[0].etag, "abc");
        assert_eq!(files[0].file_id, Some(11));
        assert_eq!(files[0].mime, "image/jpeg");
        assert!(files[0].href.ends_with("/%e5%86%99%e7%9c%9f%201.jpg"));
        assert_eq!(files[1].name, "a&b.HEIC");
        assert_eq!(files[1].mime, "image/heic");
        assert_eq!(files[1].file_id, None);
        // サブフォルダ（読んだフォルダ自身は除く）
        assert_eq!(
            parse_subfolders(SAMPLE).expect("parse"),
            vec!["sub".to_string()]
        );
    }

    #[test]
    fn builds_urls() {
        let account = NextcloudAccount {
            url: " cloud.example.com/nc/ ".into(),
            user: "me@home".into(),
            app_password: "x".into(),
        };
        assert_eq!(
            folder_url(&account, "/Photos/家族").expect("url").as_str(),
            "https://cloud.example.com/nc/remote.php/dav/files/me%40home/Photos/%E5%AE%B6%E6%97%8F/"
        );
        assert_eq!(
            folder_url(&account, "/").expect("url").as_str(),
            "https://cloud.example.com/nc/remote.php/dav/files/me%40home/"
        );
        // サーバーが返したパスは、サブパスを含めた絶対パスとしてつなぐ
        let base = base_url("http://192.168.1.5:8080").expect("base");
        assert_eq!(
            base.join("/remote.php/dav/files/me/a%20b.jpg")
                .expect("join")
                .as_str(),
            "http://192.168.1.5:8080/remote.php/dav/files/me/a%20b.jpg"
        );
        assert!(base_url("  ").is_err());
        assert_eq!(percent_decode("%E5%AE%B6%zz"), "家%zz");
    }

    #[test]
    fn prunes_oldest_files() {
        let dir = tempfile::tempdir().expect("tempdir");
        let now = std::time::SystemTime::now();
        for (i, name) in ["old", "mid", "new"].iter().enumerate() {
            let p = dir.path().join(name);
            std::fs::write(&p, vec![0u8; 100]).expect("write");
            let f = std::fs::File::options()
                .append(true)
                .open(&p)
                .expect("open");
            f.set_modified(now - std::time::Duration::from_secs(100 - i as u64 * 10))
                .expect("mtime");
        }
        std::fs::create_dir(dir.path().join("lists")).expect("mkdir");
        prune_cache(dir.path(), 250);
        assert!(!dir.path().join("old").exists());
        assert!(dir.path().join("mid").exists());
        assert!(dir.path().join("new").exists());
        assert!(dir.path().join("lists").exists());
    }
}
