//! 本文中の `attachment://<attachment_id>` 参照の抽出と作成。
//!
//! 参照の形式（`docs/spec.md` 5.2）:
//! - 画像: `![説明](attachment://<attachment_id>)`
//! - その他: `[ファイル名](attachment://<attachment_id>)`
//!
//! ほかに、表示用に段落の中の改行を残す変換（`with_hard_breaks`。D-019）を置く。

use std::ops::Range;

use markdown::mdast::Node;
use uuid::Uuid;

use crate::AttachmentMeta;

/// 参照の URL の接頭辞
pub const SCHEME: &str = "attachment://";

/// 本文中に現れる `attachment://<uuid>` を、現れた順に重複なしで返す。
///
/// UUID として読めないものは無視する。
pub fn extract_attachment_refs(content: &str) -> Vec<Uuid> {
    let mut out = Vec::new();
    let mut rest = content;
    while let Some(pos) = rest.find(SCHEME) {
        let after = &rest[pos + SCHEME.len()..];
        // UUID のハイフン付き表記は 36 文字
        let candidate: String = after
            .chars()
            .take_while(|c| c.is_ascii_hexdigit() || *c == '-')
            .collect();
        if let Ok(id) = Uuid::parse_str(&candidate)
            && !out.contains(&id)
        {
            out.push(id);
        }
        rest = &after[candidate.len()..];
    }
    out
}

/// 本文中に画像として表示する形式か（PNG / JPEG / JXL）
pub fn is_inline_image(mime: &str) -> bool {
    matches!(mime, "image/png" | "image/jpeg" | "image/jxl")
}

/// 添付を本文に書くときの参照を作る。画像は `![..](..)`、それ以外は `[..](..)`。
pub fn reference_for(meta: &AttachmentMeta) -> String {
    // ファイル名の中の [ ] は Markdown のリンクの区切りと、| は表のセルの区切りと紛れるのでエスケープする
    let label = meta
        .file_name
        .replace('[', "\\[")
        .replace(']', "\\]")
        .replace('|', "\\|");
    if is_inline_image(&meta.mime) {
        format!("![{label}]({SCHEME}{})", meta.attachment_id)
    } else {
        format!("[{label}]({SCHEME}{})", meta.attachment_id)
    }
}

/// 本文の末尾に参照を追加した新しい本文を返す（整形表示中に添付したとき＝付箋の一番下に表示）。
pub fn append_reference(content: &str, reference: &str) -> String {
    let mut s = content.trim_end_matches('\n').to_string();
    if !s.is_empty() {
        s.push_str("\n\n");
    }
    s.push_str(reference);
    s.push('\n');
    s
}

/// 本文から指定の添付への参照（`![..](attachment://id)` / `[..](attachment://id)`）を取り除く。
pub fn remove_reference(content: &str, id: Uuid) -> String {
    let target = format!("({SCHEME}{id})");
    let mut out = String::with_capacity(content.len());
    let mut rest = content;
    while let Some(pos) = rest.find(&target) {
        // 直前の `[` または `![` までさかのぼって取り除く
        let before = &rest[..pos];
        let start = before
            .rfind('[')
            .map(|i| {
                if i > 0 && before.as_bytes()[i - 1] == b'!' {
                    i - 1
                } else {
                    i
                }
            })
            .unwrap_or(pos);
        out.push_str(&rest[..start]);
        rest = &rest[pos + target.len()..];
    }
    out.push_str(rest);
    // 参照を消して空になった行の並びを詰める
    while out.contains("\n\n\n") {
        out = out.replace("\n\n\n", "\n\n");
    }
    out
}

/// 一覧などに出す付箋の名前の最大の長さ（文字数）
const DISPLAY_TITLE_CHARS: usize = 80;
/// タイトルも本文もないときの名前
pub const EMPTY_NOTE_TITLE: &str = "（空の付箋）";

/// 一覧などに出す付箋の名前: タイトルがあればタイトル、なければ本文の最初の空でない行
/// （見出し・リスト・引用・チェックボックスの記号と、リンク・画像の書式を落とす）。どちらも空なら「（空の付箋）」
pub fn display_title(title: &str, content: &str) -> String {
    let t = title.trim();
    let t = if t.is_empty() {
        // スライドショウの命令の行は名前にしない。命令の行しかなければ「スライドショウ」（D-021）
        let mut has_slideshow = false;
        let first = content
            .lines()
            .filter(|l| {
                let directive = crate::slideshow::is_directive_line(l);
                has_slideshow |= directive;
                !directive
            })
            .map(plain_line)
            .find(|l| !l.is_empty());
        match first {
            Some(l) => l,
            None if has_slideshow => crate::slideshow::SLIDESHOW_TITLE.to_string(),
            None => String::new(),
        }
    } else {
        t.to_string()
    };
    if t.is_empty() {
        EMPTY_NOTE_TITLE.to_string()
    } else {
        t.chars().take(DISPLAY_TITLE_CHARS).collect()
    }
}

/// Markdown の 1 行から、名前として出すための文字だけを取り出す
fn plain_line(line: &str) -> String {
    // 見出し・リスト・引用・チェックボックスの記号を外す（各段階で前の空白も落とす）
    let t = line.trim();
    let t = t.trim_start_matches('#').trim_start();
    let t = t.trim_start_matches(['-', '*', '>', '+']).trim_start();
    let t = t
        .strip_prefix("[ ]")
        .or_else(|| t.strip_prefix("[x]"))
        .or_else(|| t.strip_prefix("[X]"))
        .unwrap_or(t)
        .trim();
    strip_links(t).trim().to_string()
}

/// `![説明](url)` / `[文字](url)` を「説明」「文字」にする
pub(crate) fn strip_links(s: &str) -> String {
    let mut out = String::new();
    let mut rest = s;
    while let Some(open) = rest.find('[') {
        let Some(close_rel) = rest[open..].find("](") else {
            break;
        };
        let close = open + close_rel;
        let Some(end_rel) = rest[close + 2..].find(')') else {
            break;
        };
        let before = &rest[..open];
        out.push_str(before.strip_suffix('!').unwrap_or(before));
        out.push_str(&rest[open + 1..close]);
        rest = &rest[close + 2 + end_rel + 1..];
    }
    out.push_str(rest);
    out
}

/// 表示用に変換した本文と、元の本文の位置へ戻すための情報
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DisplayText {
    /// 表示に渡す本文
    pub text: String,
    /// 元の本文に加えた変更（元の本文での位置の昇順。重ならない）
    edits: Vec<Edit>,
}

/// 表示用の本文を作るときに、元の本文の `src` の範囲を `len` バイトの文字に置き換えた
#[derive(Debug, Clone, PartialEq, Eq)]
struct Edit {
    src: Range<usize>,
    len: usize,
}

impl DisplayText {
    /// 表示用の本文での範囲を、元の本文での範囲に戻す。
    ///
    /// 変えた部分（足した `\`・置き換えた画像）にかかる範囲は元の本文にないので `None`。
    pub fn to_source(&self, range: Range<usize>) -> Option<Range<usize>> {
        if range.start > range.end || range.end > self.text.len() {
            return None;
        }
        // 表示用の本文の位置 − 元の本文の位置
        let mut delta: isize = 0;
        for e in &self.edits {
            let shown_start = (e.src.start as isize + delta) as usize;
            let shown_end = shown_start + e.len;
            if range.end <= shown_start {
                // この変更（と後の変更）は範囲より後ろ
                break;
            }
            if range.start < shown_end {
                // 変えた部分と重なる
                return None;
            }
            delta += e.len as isize - e.src.len() as isize;
        }
        let back = |p: usize| (p as isize - delta) as usize;
        Some(back(range.start)..back(range.end))
    }
}

/// 段落の中のただの改行（ソフト改行）を、行末の `\`（段落の中の改行）に変えて、
/// 書いたとおりに改行して表示されるようにする（D-019）。
///
/// 文の行のすぐ下の `---` の行も、見出し（setext 見出し）ではなく区切り線として表示する
/// （付箋では改行を書いたとおりに扱うので、`---` だけの行は区切り線として書いたもの）。
///
/// Markdown として解析し、文字の中の改行だけを変えるので、コードブロック・表・
/// インラインのコード・HTML などは変えない。保存する本文は変えず、表示にだけ使う。
/// 解析できないときは元のまま返す。
pub fn with_hard_breaks(content: &str) -> DisplayText {
    display_text(content, |_| None, &[])
}

/// `with_hard_breaks` と同じ変換に加えて、画像（`![説明](url)`）の表示の幅を指定する。
///
/// `image_width` は画像の URL を受け取り、幅（論理ピクセル）を返す。`Some` を返した画像は
/// 幅を指定した `<img>` に置き換える（付箋に収まるよう画像を縮めるため。D-020）。
/// `None` を返した画像は変えない。
///
/// `replace` には、ほかに表示で置き換える範囲（元の本文での範囲と置き換える文字）を渡す
/// （スライドショウの命令の行など。D-021）。重なるものは先の方を使う。
/// その範囲の中と端にある改行には、段落の中の改行の `\` を足さない。
pub fn display_text(
    content: &str,
    image_width: impl Fn(&str) -> Option<u32>,
    replace: &[(Range<usize>, String)],
) -> DisplayText {
    let unchanged = || DisplayText {
        text: content.to_string(),
        edits: Vec::new(),
    };
    let Some(root) = parse_mdast(content) else {
        return unchanged();
    };

    // (元の本文での範囲, 置き換える文字)
    let mut replaces: Vec<(Range<usize>, String)> = Vec::new();
    let mut breaks = Vec::new();
    collect_soft_breaks(&root, content, &mut breaks);
    // 置き換える範囲の中と端の改行には `\` を足さない（段落の最後の `\` は文字として表示されるため）
    breaks.retain(|p| !replace.iter().any(|(r, _)| r.start <= *p && *p <= r.end));
    replaces.extend(breaks.into_iter().map(|p| (p..p, "\\".to_string())));
    collect_sized_images(&root, None, &image_width, &mut replaces);
    collect_setext_rules(&root, content, &mut replaces);
    collect_table_centering(&root, content, &mut replaces);
    replaces.extend(replace.iter().cloned());
    if replaces.is_empty() {
        return unchanged();
    }
    replaces.sort_by_key(|(r, _)| (r.start, r.end));
    replaces.dedup_by(|a, b| a.0 == b.0);

    let mut text = String::with_capacity(content.len() + replaces.len() * 8);
    let mut edits = Vec::with_capacity(replaces.len());
    let mut last = 0;
    for (src, with) in replaces {
        // 重なるもの（ないはず）は飛ばす
        if src.start < last || content.get(src.clone()).is_none() {
            continue;
        }
        text.push_str(&content[last..src.start]);
        text.push_str(&with);
        last = src.end;
        edits.push(Edit {
            src,
            len: with.len(),
        });
    }
    text.push_str(&content[last..]);
    DisplayText { text, edits }
}

/// 本文に出てくる画像の場所（`image_places`）
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImagePlace {
    /// 画像の URL
    pub url: String,
    /// 表のセルの中なら、そのセル
    pub cell: Option<TableCell>,
}

/// 表のセルの位置
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TableCell {
    /// 本文の中で何番目の表か（0 から）
    pub table: usize,
    /// 表の中の行（見出しの行が 0）
    pub row: usize,
    /// 行の中の列
    pub column: usize,
    /// 表の列の数
    pub columns: usize,
}

/// 本文に出てくる画像（`![..](..)`）を、現れた順に場所と一緒に返す。
/// 同じ URL が何度も出てくるときは最初の 1 つだけ返す。
///
/// 画像を付箋に収める計算（D-020）で、表のセルの中の画像を列の幅に収めるのに使う（D-031）。
pub fn image_places(content: &str) -> Vec<ImagePlace> {
    let mut out = Vec::new();
    if let Some(root) = parse_mdast(content) {
        let mut tables = 0;
        collect_image_places(&root, None, &mut tables, &mut out);
    }
    out
}

fn collect_image_places(
    node: &Node,
    cell: Option<TableCell>,
    tables: &mut usize,
    out: &mut Vec<ImagePlace>,
) {
    match node {
        Node::Image(img) => {
            if !out.iter().any(|p: &ImagePlace| p.url == img.url) {
                out.push(ImagePlace {
                    url: img.url.clone(),
                    cell,
                });
            }
        }
        Node::Table(t) => {
            let table = *tables;
            *tables += 1;
            let columns = t
                .children
                .iter()
                .map(|r| r.children().map_or(0, |c| c.len()))
                .max()
                .unwrap_or(0)
                .max(t.align.len());
            for (row, r) in t.children.iter().enumerate() {
                for (column, c) in r.children().into_iter().flatten().enumerate() {
                    let here = TableCell {
                        table,
                        row,
                        column,
                        columns,
                    };
                    collect_image_places(c, Some(here), tables, out);
                }
            }
        }
        _ => {
            for child in node.children().into_iter().flatten() {
                collect_image_places(child, cell, tables, out);
            }
        }
    }
}

/// 本文を Markdown の構文木にする。解析できなければ `None`。
///
/// 表示に使う gpui-component の TextView（既定の設定）と同じ構文（GFM ＋ 数式）にそろえる。
/// gpui-kit の rev を上げたときは TextView の `parse_options` を確かめる。
pub(crate) fn parse_mdast(content: &str) -> Option<Node> {
    let mut options = markdown::ParseOptions::gfm();
    options.constructs.math_text = true;
    options.constructs.math_flow = true;
    // markdown 1.0.0 は入力によって panic することがある（wooorm/markdown-rs#275）
    // 解析器の状態は呼び出しの外に残らないので AssertUnwindSafe でよい
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        markdown::to_mdast(content, &options)
    }))
    .ok()?
    .ok()
}

/// 幅を指定する画像を `<img>` に置き換える指定を集める。
///
/// `parent` は親の節で、段落の先頭の画像かを調べるのに使う。
fn collect_sized_images(
    node: &Node,
    parent: Option<&Node>,
    image_width: &impl Fn(&str) -> Option<u32>,
    out: &mut Vec<(Range<usize>, String)>,
) {
    if let Node::Image(img) = node {
        let (Some(pos), Some(width)) = (&img.position, image_width(&img.url)) else {
            return;
        };
        let mut html = format!(
            "<img src=\"{}\" alt=\"{}\" width=\"{width}\">",
            escape_attr(&img.url),
            escape_attr(&img.alt)
        );
        // 段落の先頭の `<img>` は、その行が HTML のブロックとして読まれ、続く行まで
        // HTML として扱われてしまう。後ろに幅のない文字を置いて段落のままにする
        if let Some(Node::Paragraph(p)) = parent
            && p.children.len() > 1
            && p.children.first().is_some_and(|c| std::ptr::eq(c, node))
        {
            html.push('\u{200B}');
        }
        out.push((pos.start.offset..pos.end.offset, html));
        return;
    }
    if let Some(children) = node.children() {
        for child in children {
            collect_sized_images(child, Some(node), image_width, out);
        }
    }
}

/// 表の区切りの行（`| --- | :-- |`）を全部の列で中央揃え（`:---:`）にする指定を集める。
///
/// 付箋の表は文字も画像もセルの中央に出す（左・右揃えは使わない。D-031）。
/// 区切りの行の中の `-` と `:` の並びだけを置き換えるので、前置き（`> ` や字下げ）はそのまま残る。
fn collect_table_centering(node: &Node, content: &str, out: &mut Vec<(Range<usize>, String)>) {
    if let Node::Table(t) = node {
        // 見出しの行の次の行が区切りの行
        let Some(head_end) = t
            .children
            .first()
            .and_then(|r| r.position().map(|p| p.end.offset))
        else {
            return;
        };
        let Some(nl) = content[head_end..].find('\n') else {
            return;
        };
        let start = head_end + nl + 1;
        let end = content[start..]
            .find('\n')
            .map_or(content.len(), |p| start + p);
        let line = &content[start..end];
        let mut i = 0;
        let bytes = line.as_bytes();
        while i < bytes.len() {
            if matches!(bytes[i], b'-' | b':') {
                let run_start = i;
                while i < bytes.len() && matches!(bytes[i], b'-' | b':') {
                    i += 1;
                }
                if line[run_start..i].contains('-') {
                    out.push((start + run_start..start + i, ":---:".to_string()));
                }
            } else {
                i += 1;
            }
        }
        return;
    }
    if let Some(children) = node.children() {
        for child in children {
            collect_table_centering(child, content, out);
        }
    }
}

/// HTML の属性の値に入れる文字をエスケープする
fn escape_attr(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('"', "&quot;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

/// 文字（`Node::Text`）の範囲にある改行の位置（CRLF は CR の位置）を集める。
/// `-` で下線を引いた見出し（setext 見出し）の下線の行の前に空行を入れる指定を集める。
///
/// 空行を挟むと、上の行はただの段落に、`---` の行は区切り線になる。
/// 引用やリストの中では、下線の行の前置き（`> ` や字下げ）を付けた空行を入れて、同じ入れ物の中に残す。
fn collect_setext_rules(node: &Node, content: &str, out: &mut Vec<(Range<usize>, String)>) {
    if let Node::Heading(h) = node {
        let Some(pos) = &h.position else { return };
        let Some(slice) = content.get(pos.start.offset..pos.end.offset) else {
            return;
        };
        // 下線の行（見出しの最後の行）。ATX 見出し（`## 題`）は 1 行なので当たらない
        let Some(nl) = slice.trim_end_matches(['\n', '\r']).rfind('\n') else {
            return;
        };
        let line_start = pos.start.offset + nl + 1;
        let line = &content[line_start..pos.end.offset];
        let Some(dash) = line.find('-') else { return };
        let underline = line[dash..].trim_end();
        if underline.is_empty() || !underline.bytes().all(|b| b == b'-') {
            return;
        }
        // 前置きの後ろの空白は空行に要らない
        let prefix = line[..dash].trim_end();
        out.push((line_start..line_start, format!("{prefix}\n")));
        return;
    }
    if let Some(children) = node.children() {
        for child in children {
            collect_setext_rules(child, content, out);
        }
    }
}

fn collect_soft_breaks(node: &Node, content: &str, out: &mut Vec<usize>) {
    if let Node::Text(t) = node {
        let Some(pos) = &t.position else { return };
        let Some(slice) = content.get(pos.start.offset..pos.end.offset) else {
            return;
        };
        for (i, _) in slice.match_indices('\n') {
            let mut p = pos.start.offset + i;
            if p > 0 && content.as_bytes()[p - 1] == b'\r' {
                p -= 1;
            }
            out.push(p);
        }
        return;
    }
    if let Some(children) = node.children() {
        for child in children {
            collect_soft_breaks(child, content, out);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Utc;

    fn meta(name: &str, mime: &str) -> AttachmentMeta {
        AttachmentMeta {
            attachment_id: Uuid::now_v7(),
            note_id: Uuid::now_v7(),
            sha256: "00".repeat(32),
            file_name: name.into(),
            mime: mime.into(),
            size: 1,
            created_at: Utc::now(),
        }
    }

    #[test]
    fn extracts_refs_in_order_without_duplicates() {
        let a = Uuid::now_v7();
        let b = Uuid::now_v7();
        let text = format!(
            "前 ![画像](attachment://{a}) 中 [資料.pdf](attachment://{b}) 後 ![再](attachment://{a}) attachment://xyz"
        );
        assert_eq!(extract_attachment_refs(&text), vec![a, b]);
        assert!(extract_attachment_refs("参照なし").is_empty());
    }

    #[test]
    fn builds_image_and_link_references() {
        let img = meta("写真.png", "image/png");
        assert_eq!(
            reference_for(&img),
            format!("![写真.png](attachment://{})", img.attachment_id)
        );
        let jxl = meta("a.jxl", "image/jxl");
        assert!(reference_for(&jxl).starts_with("!["));
        // WebP は画像として表示しない（チップ表示）
        let webp = meta("b.webp", "image/webp");
        assert!(reference_for(&webp).starts_with("[b.webp]"));
        let odd = meta("a[1].txt", "text/plain");
        assert!(reference_for(&odd).starts_with("[a\\[1\\].txt]"));
        let pipe = meta("a|b.png", "image/png");
        assert!(reference_for(&pipe).starts_with("![a\\|b.png]"));
    }

    #[test]
    fn image_places_know_table_cells() {
        let src = "![上](u1)\n\n| a | b |\n| --- | --- |\n| ![左](u2) | x ![右](u3) |\n\n![上](u1)\n\n| c |\n| - |\n| ![別](u4) |";
        let places = image_places(src);
        let urls: Vec<_> = places.iter().map(|p| p.url.as_str()).collect();
        assert_eq!(urls, ["u1", "u2", "u3", "u4"]);
        assert_eq!(places[0].cell, None);
        let cell = |table, row, column, columns| {
            Some(TableCell {
                table,
                row,
                column,
                columns,
            })
        };
        assert_eq!(places[1].cell, cell(0, 1, 0, 2));
        assert_eq!(places[2].cell, cell(0, 1, 1, 2));
        assert_eq!(places[3].cell, cell(1, 1, 0, 1));
    }

    #[test]
    fn append_and_remove_reference() {
        let m = meta("x.png", "image/png");
        let r = reference_for(&m);
        let s = append_reference("本文\n", &r);
        assert_eq!(s, format!("本文\n\n{r}\n"));
        assert_eq!(append_reference("", &r), format!("{r}\n"));
        let removed = remove_reference(&s, m.attachment_id);
        assert_eq!(removed.trim_end(), "本文");
        assert!(extract_attachment_refs(&removed).is_empty());
    }

    #[test]
    fn display_title_prefers_title_then_first_line() {
        assert_eq!(display_title(" 買い物 ", "# 見出し"), "買い物");
        assert_eq!(display_title("", "\n\n# 見出し\n本文"), "見出し");
        assert_eq!(display_title("", "- [ ] 牛乳を買う"), "牛乳を買う");
        assert_eq!(display_title("", "> 引用"), "引用");
        assert_eq!(
            display_title("", "![地図](attachment://x) と [資料](https://e.x/a)"),
            "地図 と 資料"
        );
        assert_eq!(display_title("  ", "  \n "), EMPTY_NOTE_TITLE);
        // スライドショウの命令の行は飛ばす
        assert_eq!(
            display_title("", "slideshow(添付)\n家族の写真"),
            "家族の写真"
        );
        assert_eq!(
            display_title("", "slideshow(添付, 3秒)\n"),
            "スライドショウ"
        );
        assert_eq!(display_title(&"あ".repeat(100), "").chars().count(), 80);
    }

    #[test]
    fn soft_breaks_become_hard_breaks() {
        let d = with_hard_breaks("一行目\n二行目\n\n次の段落");
        assert_eq!(d.text, "一行目\\\n二行目\n\n次の段落");
        // CRLF は CR の前に入れる
        assert_eq!(with_hard_breaks("a\r\nb").text, "a\\\r\nb");
        // 強調・引用・リストの中も
        assert_eq!(with_hard_breaks("**a\nb**").text, "**a\\\nb**");
        assert_eq!(with_hard_breaks("> a\n> b").text, "> a\\\n> b");
        assert_eq!(with_hard_breaks("- a\n  b").text, "- a\\\n  b");
    }

    #[test]
    fn dash_line_under_text_is_rule() {
        // 文の行のすぐ下の `---` は見出しではなく区切り線にする
        let d = with_hard_breaks("上\n---\n下");
        assert_eq!(d.text, "上\n\n---\n下");
        let root = parse_mdast(&d.text).unwrap();
        let kinds: Vec<_> = root
            .children()
            .unwrap()
            .iter()
            .map(|n| matches!(n, Node::ThematicBreak(_)))
            .collect();
        assert_eq!(kinds, [false, true, false]);
        // 元の本文の位置に戻せる
        assert_eq!(d.to_source(0..3), Some(0..3));
        // 複数行の段落でも、改行は残して区切り線にする
        assert_eq!(with_hard_breaks("a\nb\n---").text, "a\\\nb\n\n---");
        // 引用・リストの中では同じ入れ物に残す
        assert_eq!(with_hard_breaks("> a\n> ---").text, "> a\n>\n> ---");
        assert_eq!(with_hard_breaks("- a\n  ---").text, "- a\n\n  ---");
        // `===` の見出し・ATX の見出し・空行を挟んだ区切り線は変えない
        assert_eq!(with_hard_breaks("a\n===").text, "a\n===");
        assert_eq!(with_hard_breaks("## a").text, "## a");
        assert_eq!(with_hard_breaks("a\n\n---").text, "a\n\n---");
        // 画像の前の改行も残す
        assert_eq!(
            with_hard_breaks("文\n![x](attachment://y)").text,
            "文\\\n![x](attachment://y)"
        );
    }

    #[test]
    fn hard_breaks_leave_other_blocks_alone() {
        for s in [
            "```\na\nb\n```",
            "`a\nb`",
            // 表は区切りの行だけ中央揃えに変わる（tables_are_centered）
            "| a | b |\n|:---:|:---:|\n| 1 | 2 |",
            "- a\n- b",
            "# 見出し\n本文",
            "a  \nb",
            "a\\\nb",
            "$$\nx\ny\n$$",
            "",
            "一行だけ",
        ] {
            assert_eq!(with_hard_breaks(s).text, s, "{s:?}");
        }
        // 見出しの後の段落の中の改行だけ変える
        assert_eq!(
            with_hard_breaks("# 見出し\n本文\n続き").text,
            "# 見出し\n本文\\\n続き"
        );
    }

    #[test]
    fn display_ranges_map_back_to_source() {
        let src = "メモ\n続き\n\n- [ ] やること\n  説明\n- [x] 済み";
        let d = with_hard_breaks(src);
        assert_eq!(
            d.text,
            "メモ\\\n続き\n\n- [ ] やること\\\n  説明\n- [x] 済み"
        );
        for marker in ["- [ ] やること", "- [x] 済み"] {
            let shown = d.text.find(marker).unwrap();
            let range = d.to_source(shown..shown + marker.len()).unwrap();
            assert_eq!(&src[range], marker);
        }
        // 足した `\` を含む範囲は戻せない
        let slash = d.text.find('\\').unwrap();
        assert_eq!(d.to_source(slash..slash + 1), None);
        assert_eq!(d.to_source(0..d.text.len() + 1), None);
    }

    #[test]
    fn tables_are_centered() {
        let src = "| a | b |\n|---|:--|\n| 1 | 2 |\n\n> | c |\n> | --: |\n> | 3 |\n";
        let d = display_text(src, |_| None, &[]);
        assert_eq!(
            d.text,
            "| a | b |\n|:---:|:---:|\n| 1 | 2 |\n\n> | c |\n> | :---: |\n> | 3 |\n"
        );
        // 区切りの行の後ろの位置も元の本文に戻せる
        let three = d.text.find('3').unwrap();
        assert_eq!(
            d.to_source(three..three + 1),
            Some(src.find('3').unwrap()..src.find('3').unwrap() + 1)
        );
    }

    #[test]
    fn sized_images_become_img_tags() {
        let src = "前\n\n![写真 \"1\"](attachment://a)\n\n![b](attachment://b)\n";
        let d = display_text(src, |url| (url == "attachment://a").then_some(120), &[]);
        assert_eq!(
            d.text,
            "前\n\n<img src=\"attachment://a\" alt=\"写真 &quot;1&quot;\" width=\"120\">\n\n![b](attachment://b)\n"
        );
        // 幅を指定しなければ with_hard_breaks と同じ
        assert_eq!(display_text(src, |_| None, &[]), with_hard_breaks(src));
    }

    #[test]
    fn sized_image_at_paragraph_start_stays_in_paragraph() {
        // 画像の後に同じ段落の行が続くときは、幅のない文字を置いて HTML のブロックにしない
        let d = display_text("![a](u)\n説明", |_| Some(50), &[]);
        assert_eq!(
            d.text,
            "<img src=\"u\" alt=\"a\" width=\"50\">\u{200B}\\\n説明"
        );
        // 文の途中の画像には置かない
        let d = display_text("文 ![a](u)", |_| Some(50), &[]);
        assert_eq!(d.text, "文 <img src=\"u\" alt=\"a\" width=\"50\">");
        // コードの中の画像の書式は変えない
        let code = "```\n![a](u)\n```";
        assert_eq!(display_text(code, |_| Some(50), &[]).text, code);
    }

    #[test]
    fn ranges_map_back_across_sized_images() {
        let src = "![a](attachment://x)\n\n- [ ] やること\n  続き\n- [x] 済み";
        let d = display_text(src, |_| Some(80), &[]);
        for marker in ["- [ ] やること", "- [x] 済み", "[ ]"] {
            let shown = d.text.find(marker).unwrap();
            let range = d.to_source(shown..shown + marker.len()).unwrap();
            assert_eq!(&src[range], marker);
        }
        // 置き換えた画像にかかる範囲は戻せない
        let img = d.text.find("<img").unwrap();
        assert_eq!(d.to_source(img..img + 4), None);
        assert_eq!(d.to_source(img + 1..img + 1), None);
        // 空の範囲は変えた部分の前後なら戻せる
        assert_eq!(d.to_source(0..0), Some(0..0));
        let end = d.text.find('\n').unwrap();
        assert_eq!(
            d.to_source(end..end),
            Some(src.find('\n').unwrap()..src.find('\n').unwrap())
        );
    }

    #[test]
    fn extra_replacements_map_back() {
        let src = "メモ\nslideshow(添付)\n\n- [ ] やること";
        let start = src.find("slideshow").unwrap();
        let range = start..start + "slideshow(添付)".len();
        let d = display_text(src, |_| None, &[(range, "![スライドショウ](x:0)".into())]);
        assert_eq!(d.text, "メモ\\\n![スライドショウ](x:0)\n\n- [ ] やること");
        let shown = d.text.find("- [ ]").unwrap();
        let back = d.to_source(shown..shown + 5).unwrap();
        assert_eq!(&src[back], "- [ ]");
    }
}
