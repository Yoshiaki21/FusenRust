//! 編集中の「＋」メニューから Markdown を挿入する（docs/decisions.md D-023）。
//!
//! 本文と選択範囲（UTF-8 のバイト位置）から「どこを何に置き換え、置き換えた後どこを選ぶか」を返す。
//! エディタはこの結果どおりに置き換えるだけにする（Android 版でも同じ挿入にできるよう core に置く）。

use std::ops::Range;

/// 挿入するもの
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Snippet {
    /// `- [ ] `（行の先頭）
    Checkbox,
    /// `- `（行の先頭）
    Bullet,
    /// `1. `（行の先頭。複数行なら 1. 2. 3. と振る）
    Numbered,
    /// 表のひな形（前後に空行を入れる）
    Table,
}

/// 本文の書き換え: `range` を `text` に置き換え、置き換えた後の本文で `selection` を選ぶ
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SnippetEdit {
    pub range: Range<usize>,
    pub text: String,
    pub selection: Range<usize>,
}

/// 表のひな形の見出し（挿入後に最初の見出しを選んでおき、そのまま打ち替えられるようにする）
const TABLE_FIRST_HEADER: &str = "見出し1";
const TABLE: &str = "| 見出し1 | 見出し2 |\n| --- | --- |\n|  |  |";

/// `selection` の位置に `snippet` を挿入する書き換えを作る
pub fn insert_snippet(content: &str, selection: Range<usize>, snippet: Snippet) -> SnippetEdit {
    let selection = clamp(content, selection);
    match snippet {
        Snippet::Table => insert_table(content, selection),
        _ => prefix_lines(content, selection, snippet),
    }
}

/// 範囲を本文の中・文字の境界に収める
fn clamp(content: &str, r: Range<usize>) -> Range<usize> {
    let fix = |mut i: usize| {
        i = i.min(content.len());
        while !content.is_char_boundary(i) {
            i -= 1;
        }
        i
    };
    let (s, e) = (fix(r.start), fix(r.end));
    s.min(e)..s.max(e)
}

fn line_start(content: &str, i: usize) -> usize {
    content[..i].rfind('\n').map_or(0, |p| p + 1)
}

fn line_end(content: &str, i: usize) -> usize {
    content[i..].find('\n').map_or(content.len(), |p| i + p)
}

/// 行の先頭のリストの印（字下げ・印・チェックボックスの長さ）
struct Marker {
    /// 字下げの長さ
    indent: usize,
    /// 字下げの後ろの印（`- ` `1. ` `- [ ] ` など）の長さ。印がなければ 0
    len: usize,
    /// 箇条書き（`-` `*` `+`）か
    bullet: bool,
    /// チェックボックスがあるか
    checkbox: bool,
}

fn marker(line: &str) -> Marker {
    let indent = line.len() - line.trim_start_matches([' ', '\t']).len();
    let rest = &line[indent..];
    let none = Marker {
        indent,
        len: 0,
        bullet: false,
        checkbox: false,
    };
    // 箇条書き
    if let Some(after) = ["- ", "* ", "+ "].iter().find_map(|m| rest.strip_prefix(m)) {
        for cb in ["[ ] ", "[x] ", "[X] "] {
            if after.starts_with(cb) {
                return Marker {
                    indent,
                    len: 2 + cb.len(),
                    bullet: true,
                    checkbox: true,
                };
            }
        }
        // 行末のチェックボックス（中身がまだない）
        if ["[ ]", "[x]", "[X]"].contains(&after.trim_end()) {
            return Marker {
                indent,
                len: rest.trim_end().len(),
                bullet: true,
                checkbox: true,
            };
        }
        return Marker {
            indent,
            len: 2,
            bullet: true,
            checkbox: false,
        };
    }
    // 番号付きリスト（1〜9 桁の数字と `. ` か `) `）
    let digits = rest.len() - rest.trim_start_matches(|c: char| c.is_ascii_digit()).len();
    if (1..=9).contains(&digits) {
        let after = &rest[digits..];
        if after.starts_with(". ") || after.starts_with(") ") {
            return Marker {
                indent,
                len: digits + 2,
                ..none
            };
        }
    }
    none
}

/// 行の先頭に印を付ける（チェックボックス・箇条書き・番号付きリスト）
fn prefix_lines(content: &str, selection: Range<usize>, snippet: Snippet) -> SnippetEdit {
    let start = line_start(content, selection.start);
    // 次の行の先頭までを選んでいる（行ごと選んだ）ときは、その次の行は含めない
    let last = if selection.end > selection.start
        && selection.end > start
        && line_start(content, selection.end) == selection.end
    {
        selection.end - 1
    } else {
        selection.end
    };
    let end = line_end(content, last.max(start));
    let block = &content[start..end];
    let multi = block.contains('\n');

    let mut out = String::with_capacity(block.len() + 16);
    let mut number = 0;
    // 1 行だけのとき: カーソルを動かす量を求めるため、元と新しい印の長さを覚える
    let (mut old_prefix, mut new_prefix) = (0, 0);
    for (i, line) in block.split('\n').enumerate() {
        if i > 0 {
            out.push('\n');
        }
        // 複数行のときは空行を飛ばす
        if multi && line.trim().is_empty() {
            out.push_str(line);
            continue;
        }
        let m = marker(line);
        let indent = &line[..m.indent];
        let text = &line[m.indent + m.len..];
        let new_marker = match snippet {
            // 既にチェックボックスなら変えない（チェックの状態を残す）
            Snippet::Checkbox if m.checkbox => line[m.indent..m.indent + m.len].to_string(),
            Snippet::Checkbox => "- [ ] ".to_string(),
            // 既に箇条書きなら印は変えない（`*` も `-` のまま残す）
            Snippet::Bullet if m.bullet && !m.checkbox => {
                line[m.indent..m.indent + m.len].to_string()
            }
            Snippet::Bullet => "- ".to_string(),
            Snippet::Numbered => {
                number += 1;
                format!("{number}. ")
            }
            Snippet::Table => unreachable!("表は insert_table で扱う"),
        };
        old_prefix = m.indent + m.len;
        new_prefix = m.indent + new_marker.len();
        out.push_str(indent);
        out.push_str(&new_marker);
        out.push_str(text);
    }

    let selection = if multi {
        // 複数行は書き換えた行を選んだままにする
        start..start + out.len()
    } else {
        // 1 行: カーソルは文字と一緒に動かす。印より前にあったら印の後ろへ
        let caret = selection.end;
        let caret = if caret >= start + old_prefix {
            caret + new_prefix - old_prefix
        } else {
            start + new_prefix
        };
        caret..caret
    };
    SnippetEdit {
        range: start..end,
        text: out,
        selection,
    }
}

/// 表のひな形を、カーソルのある行の後ろ（空行ならその行）に、前後に空行を入れて挿入する
fn insert_table(content: &str, selection: Range<usize>) -> SnippetEdit {
    let ls = line_start(content, selection.end);
    let le = line_end(content, selection.end);
    // 空行（空白だけを含む）ならその行に置く。文字がある行なら、その行の後ろに置く
    let range = if content[ls..le].trim().is_empty() {
        ls..le
    } else {
        le..le
    };
    let before = &content[..range.start];
    let after = &content[range.end..];
    let pre = if before.is_empty() || before.ends_with("\n\n") {
        ""
    } else if before.ends_with('\n') {
        "\n"
    } else {
        "\n\n"
    };
    let post = if after.is_empty() || after.starts_with("\n\n") {
        ""
    } else if after.starts_with('\n') {
        "\n"
    } else {
        "\n\n"
    };
    let text = format!("{pre}{TABLE}{post}");
    // 最初の見出しを選ぶ（`| ` の後ろ）
    let first = range.start + pre.len() + 2;
    SnippetEdit {
        range,
        text,
        selection: first..first + TABLE_FIRST_HEADER.len(),
    }
}

/// 添付の参照（`![名前](attachment://…)`）を `selection` の位置に挿入する書き換えを作る。
///
/// - 表の行（`|` で始まる行）の中では、セルの中に書けるよう改行を足さない（D-031）
/// - それ以外は 1 行として入れる（行の途中なら前に、後ろが行末でなければ後ろに改行を足す）
///
/// 挿入後はカーソルを挿入した文字の後ろに置く。
pub fn insert_reference(content: &str, selection: Range<usize>, reference: &str) -> SnippetEdit {
    let range = clamp(content, selection);
    let line = &content[line_start(content, range.start)..line_end(content, range.start)];
    let same_line = !content[range.clone()].contains('\n');
    let text = if same_line && line.trim_start().starts_with('|') {
        reference.to_string()
    } else {
        let before = if range.start > 0 && !content[..range.start].ends_with('\n') {
            "\n"
        } else {
            ""
        };
        let after = if content[range.end..].starts_with('\n') {
            ""
        } else {
            "\n"
        };
        format!("{before}{reference}{after}")
    };
    let caret = range.start + text.len();
    SnippetEdit {
        range,
        text,
        selection: caret..caret,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 書き換えを当てた本文と、選んでいる文字（カーソルなら `|`）
    fn apply(content: &str, sel: Range<usize>, s: Snippet) -> (String, String) {
        let e = insert_snippet(content, sel, s);
        let mut out = content.to_string();
        out.replace_range(e.range.clone(), &e.text);
        let picked = if e.selection.is_empty() {
            format!(
                "{}|{}",
                &out[..e.selection.start],
                &out[e.selection.start..]
            )
        } else {
            out[e.selection.clone()].to_string()
        };
        (out, picked)
    }

    #[test]
    fn checkbox_on_empty_and_text_lines() {
        let (out, at) = apply("", 0..0, Snippet::Checkbox);
        assert_eq!(out, "- [ ] ");
        assert_eq!(at, "- [ ] |");
        // カーソルは文字と一緒に動く
        let (out, at) = apply("買い物\n牛乳", 13..13, Snippet::Checkbox);
        assert_eq!(out, "買い物\n- [ ] 牛乳");
        assert_eq!(at, "買い物\n- [ ] 牛|乳");
        // 箇条書きの行はチェックボックスにする。字下げは残す
        let (out, _) = apply("  - 卵", 0..0, Snippet::Checkbox);
        assert_eq!(out, "  - [ ] 卵");
        // 既にチェックボックスなら二重に付けない（チェックも残す）
        let (out, _) = apply("- [x] 済み", 3..3, Snippet::Checkbox);
        assert_eq!(out, "- [x] 済み");
        // 番号付きリストの行
        let (out, _) = apply("3. 三", 0..0, Snippet::Checkbox);
        assert_eq!(out, "- [ ] 三");
    }

    #[test]
    fn prefixes_every_selected_line_and_skips_blank_lines() {
        let src = "前\nA\n\nB\nC\n後";
        // A〜C を選ぶ（C の行末まで）
        let sel = src.find('A').unwrap()..src.find('C').unwrap() + 1;
        let (out, picked) = apply(src, sel, Snippet::Numbered);
        assert_eq!(out, "前\n1. A\n\n2. B\n3. C\n後");
        assert_eq!(picked, "1. A\n\n2. B\n3. C");
        // 行ごと選んだ（次の行の先頭まで）ときは、次の行は含めない
        let sel = src.find('A').unwrap()..src.find('後').unwrap();
        let (out, _) = apply(src, sel, Snippet::Bullet);
        assert_eq!(out, "前\n- A\n\n- B\n- C\n後");
    }

    #[test]
    fn bullet_keeps_existing_bullets_and_drops_checkboxes() {
        let (out, _) = apply("* 星", 0..0, Snippet::Bullet);
        assert_eq!(out, "* 星");
        let (out, _) = apply("- [ ] 未", 0..0, Snippet::Bullet);
        assert_eq!(out, "- 未");
        let (out, at) = apply("10) 十", 0..0, Snippet::Bullet);
        assert_eq!(out, "- 十");
        assert_eq!(at, "- |十", "印より前のカーソルは印の後ろへ");
    }

    #[test]
    fn numbered_renumbers() {
        let (out, _) = apply("5. 五\n- 六", 0..9, Snippet::Numbered);
        assert_eq!(out, "1. 五\n2. 六");
    }

    #[test]
    fn table_has_blank_lines_around() {
        // 文のある行の後ろに置き、前後に空行を入れる
        let (out, picked) = apply("文\n次", 0..0, Snippet::Table);
        assert_eq!(out, format!("文\n\n{TABLE}\n\n次"));
        assert_eq!(picked, "見出し1");
        // 空の本文
        let (out, _) = apply("", 0..0, Snippet::Table);
        assert_eq!(out, TABLE);
        // 空行の上ならその行に置く
        let (out, _) = apply("上\n\n\n下", 5..5, Snippet::Table);
        assert_eq!(out, format!("上\n\n{TABLE}\n\n下"));
        // 最後の行
        let (out, _) = apply("末尾", 6..6, Snippet::Table);
        assert_eq!(out, format!("末尾\n\n{TABLE}"));
    }

    /// 参照の挿入を当てた本文（カーソルを `^` で示す）
    fn apply_reference(content: &str, sel: Range<usize>) -> String {
        let e = insert_reference(content, sel, "![a](attachment://x)");
        let mut out = content.to_string();
        out.replace_range(e.range.clone(), &e.text);
        assert!(e.selection.is_empty());
        out.insert(e.selection.start, '^');
        out
    }

    #[test]
    fn reference_is_its_own_line_outside_tables() {
        assert_eq!(apply_reference("", 0..0), "![a](attachment://x)\n^");
        // 行の途中: 前後に改行を足す
        assert_eq!(
            apply_reference("前後", 3..3),
            "前\n![a](attachment://x)\n^後"
        );
        // 空行の上: 後ろの改行はそのまま使う
        assert_eq!(
            apply_reference("上\n\n下", 4..4),
            "上\n![a](attachment://x)^\n下"
        );
        // 選んだ文字は置き換える
        assert_eq!(apply_reference("消す\n", 0..6), "![a](attachment://x)^\n");
    }

    #[test]
    fn reference_stays_in_table_cell() {
        let src = "| 見出し |\n| --- |\n|  |";
        let at = src.rfind("  ").unwrap() + 1;
        assert_eq!(
            apply_reference(src, at..at),
            "| 見出し |\n| --- |\n| ![a](attachment://x)^ |"
        );
        // 字下げした表の行も
        assert_eq!(
            apply_reference("  | x |", 4..4),
            "  | ![a](attachment://x)^x |"
        );
        // 表の行をまたぐ選択は 1 行として入れる
        let src = "| a |\n| b |";
        assert_eq!(apply_reference(src, 2..9), "| \n![a](attachment://x)\n^ |");
    }

    #[test]
    fn out_of_range_selection_is_clamped() {
        // 文字の途中・本文の外を指しても壊れない
        let e = insert_snippet("あ", 1..99, Snippet::Checkbox);
        assert_eq!(e.range, 0..3);
        assert_eq!(e.text, "- [ ] あ");
    }
}
