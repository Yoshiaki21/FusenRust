//! 一覧のカードに出す本文の抜粋（Android 版。docs/android-spec.md 7.2）。
//!
//! 本文を行ごとに見て、見出し・リスト・チェックボックスなどの種類と、書式の記号を落とした文字にする。
//! 付箋は改行を書いたとおりに表示する（D-019）ので、Markdown の段落ではなく 1 行を 1 行として扱う。
//! 画像・添付だけの行、区切り線、コードブロックの囲み、表の区切りの行は出さない。

use crate::markdown::{SCHEME, strip_links};

/// 抜粋の 1 行の種類
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExcerptKind {
    /// ただの文（番号付きリスト・引用・表の行も、記号を文字に含めてこれにする）
    Text,
    /// 見出し
    Heading,
    /// 箇条書き
    Bullet,
    /// チェックボックス（`checked` は印が付いているか）
    Checkbox { checked: bool },
    /// コードブロックの中
    Code,
}

/// 抜粋の 1 行
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExcerptLine {
    pub kind: ExcerptKind,
    /// リストの深さ（0 から）
    pub indent: u8,
    pub text: String,
}

/// 1 行の文字の上限（カードでは折り返すので、長すぎる行だけ切る）
const LINE_CHARS: usize = 200;

/// 本文の最初の `max_lines` 行ぶんの抜粋。空の行は詰める
pub fn excerpt(content: &str, max_lines: usize) -> Vec<ExcerptLine> {
    let mut out = Vec::new();
    let mut in_code = false;
    for raw in content.lines() {
        if out.len() >= max_lines {
            break;
        }
        let trimmed = raw.trim();
        if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
            in_code = !in_code;
            continue;
        }
        if in_code {
            if !trimmed.is_empty() {
                out.push(line(ExcerptKind::Code, 0, raw.trim_end()));
            }
            continue;
        }
        if let Some(l) = parse_line(raw) {
            out.push(l);
        }
    }
    out
}

fn line(kind: ExcerptKind, indent: u8, text: &str) -> ExcerptLine {
    ExcerptLine {
        kind,
        indent,
        text: text.chars().take(LINE_CHARS).collect(),
    }
}

/// コードブロックの外の 1 行。出さない行は `None`
fn parse_line(raw: &str) -> Option<ExcerptLine> {
    let t = raw.trim();
    if t.is_empty() || is_rule(t) || is_table_separator(t) {
        return None;
    }
    // 字下げ 2 文字（タブは 4 文字）ごとにリストを 1 段深くする
    let width: usize = raw
        .chars()
        .take_while(|c| c.is_whitespace())
        .map(|c| if c == '\t' { 4 } else { 1 })
        .sum();
    let indent = u8::try_from(width / 2).unwrap_or(u8::MAX);

    // 見出し
    let hashes = t.chars().take_while(|c| *c == '#').count();
    if (1..=6).contains(&hashes) && t[hashes..].starts_with(' ') {
        return text_line(ExcerptKind::Heading, 0, &t[hashes..]);
    }
    // 箇条書き・チェックボックス
    if let Some(rest) = ["- ", "* ", "+ "].iter().find_map(|m| t.strip_prefix(m)) {
        let rest = rest.trim_start();
        let check = rest
            .strip_prefix("[ ]")
            .map(|r| (false, r))
            .or_else(|| rest.strip_prefix("[x]").map(|r| (true, r)))
            .or_else(|| rest.strip_prefix("[X]").map(|r| (true, r)));
        return match check {
            Some((checked, r)) => text_line(ExcerptKind::Checkbox { checked }, indent, r)
                // 文のないチェックボックスも出す（書きかけのチェックリスト）
                .or_else(|| Some(line(ExcerptKind::Checkbox { checked }, indent, ""))),
            None => text_line(ExcerptKind::Bullet, indent, rest),
        };
    }
    // 引用は記号を落とした文にする
    if let Some(rest) = t.strip_prefix('>') {
        return text_line(ExcerptKind::Text, 0, rest);
    }
    // 表の行は列を「 | 」でつなぐ
    if t.starts_with('|') {
        let cells: Vec<String> = t
            .trim_matches('|')
            .split('|')
            .map(|c| inline_plain(c.trim()))
            .collect();
        return text_line(ExcerptKind::Text, 0, &cells.join(" | "));
    }
    // 番号付きリストは番号を残したまま文にする
    text_line(ExcerptKind::Text, indent, t)
}

/// 書式を落として空でなければ 1 行にする
fn text_line(kind: ExcerptKind, indent: u8, s: &str) -> Option<ExcerptLine> {
    let plain = inline_plain(s.trim());
    (!plain.is_empty()).then(|| line(kind, indent, &plain))
}

/// 行の中の書式（画像・添付の参照・リンク・強調・取り消し線・インラインのコード）を落とす
fn inline_plain(s: &str) -> String {
    let no_images = drop_attachment_images(s);
    let linked = strip_links(&no_images);
    let mut out = linked;
    for mark in ["**", "__", "~~", "`"] {
        out = out.replace(mark, "");
    }
    out.trim().to_string()
}

/// `![説明](attachment://…)` の画像は抜粋に出さない（カードには縮小画像を別に出す）。
/// ファイルの添付 `[名前](attachment://…)` は名前を残す
fn drop_attachment_images(s: &str) -> String {
    let mut out = String::new();
    let mut rest = s;
    while let Some(start) = rest.find("![") {
        let after = &rest[start..];
        let end = after
            .find("](")
            .and_then(|m| after[m..].find(')').map(|e| (m, m + e)));
        match end {
            Some((m, e)) if after[m + 2..e].starts_with(SCHEME) => {
                out.push_str(&rest[..start]);
                rest = &after[e + 1..];
            }
            _ => {
                out.push_str(&rest[..start + 2]);
                rest = &after[2..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// 区切り線（`---`・`***`・`___`。間の空白は許す）
fn is_rule(t: &str) -> bool {
    let chars: Vec<char> = t.chars().filter(|c| !c.is_whitespace()).collect();
    chars.len() >= 3 && ['-', '*', '_'].iter().any(|m| chars.iter().all(|c| c == m))
}

/// 表の見出しの下の区切りの行（`|---|:--:|`）
fn is_table_separator(t: &str) -> bool {
    t.starts_with('|') && t.contains('-') && t.chars().all(|c| matches!(c, '|' | '-' | ':' | ' '))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kinds(content: &str) -> Vec<(ExcerptKind, u8, String)> {
        excerpt(content, 20)
            .into_iter()
            .map(|l| (l.kind, l.indent, l.text))
            .collect()
    }

    #[test]
    fn lines_keep_their_kind_and_lose_markup() {
        let c = "# 買い物\n\n- [ ] **牛乳**\n  - [x] パン\n- メモ [リンク](https://example.com)\n1. 一つ目\n> 引用\n";
        assert_eq!(
            kinds(c),
            vec![
                (ExcerptKind::Heading, 0, "買い物".into()),
                (ExcerptKind::Checkbox { checked: false }, 0, "牛乳".into()),
                (ExcerptKind::Checkbox { checked: true }, 1, "パン".into()),
                (ExcerptKind::Bullet, 0, "メモ リンク".into()),
                (ExcerptKind::Text, 0, "1. 一つ目".into()),
                (ExcerptKind::Text, 0, "引用".into()),
            ]
        );
    }

    #[test]
    fn attachment_images_rules_and_fences_are_dropped() {
        let id = "0190a1b2-c3d4-7e5f-8a9b-0c1d2e3f4a5b";
        let c = format!(
            "![写真](attachment://{id})\n---\n```\nlet a = 1;\n```\n[資料.pdf](attachment://{id})\n|a|b|\n|---|---|\n|1|2|"
        );
        assert_eq!(
            kinds(&c),
            vec![
                (ExcerptKind::Code, 0, "let a = 1;".into()),
                (ExcerptKind::Text, 0, "資料.pdf".into()),
                (ExcerptKind::Text, 0, "a | b".into()),
                (ExcerptKind::Text, 0, "1 | 2".into()),
            ]
        );
    }

    #[test]
    fn empty_checkbox_is_kept_and_lines_are_limited() {
        assert_eq!(
            kinds("- [ ] "),
            vec![(ExcerptKind::Checkbox { checked: false }, 0, String::new())]
        );
        let many = (0..30).map(|i| format!("行{i}\n")).collect::<String>();
        assert_eq!(excerpt(&many, 8).len(), 8);
    }

    #[test]
    fn web_images_keep_their_alt_text() {
        assert_eq!(
            kinds("![図](https://example.com/a.png) 説明"),
            vec![(ExcerptKind::Text, 0, "図 説明".into())]
        );
    }
}
