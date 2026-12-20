//! 本文の整形表示に使うブロックの列（Android 版の編集画面。docs/android-spec.md 7.3・D-027）。
//!
//! Markdown の解析は core（markdown クレート）で行い、表示側はブロックを並べて描くだけにする
//! （デスクトップと同じ解析・同じ改行の扱い（D-019）にするため）。
//! チェックボックスは元の本文での `[ ]` / `[x]` の位置を持ち、[`toggle_task`] で書き換える。

use std::ops::Range;

use markdown::mdast::Node;

use crate::markdown::{parse_mdast, with_hard_breaks};

/// 文字の飾り
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Span {
    pub text: String,
    pub bold: bool,
    pub italic: bool,
    pub strike: bool,
    pub code: bool,
    /// リンク先（`attachment://…` を含む）
    pub link: Option<String>,
    /// 画像（URL。`text` は説明の文字）。表のセルでは画像として描き、ほかの場所では説明の文字にする
    pub image: Option<String>,
}

/// リストの項目の印
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ItemMarker {
    Bullet,
    Number(u32),
    /// チェックボックス。`marker` は元の本文での `[ ]` / `[x]` のバイト位置（求められなければ `None`）
    Task {
        checked: bool,
        marker: Option<Range<usize>>,
    },
}

/// 整形表示の 1 ブロック
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Block {
    Heading {
        level: u8,
        spans: Vec<Span>,
    },
    Paragraph {
        spans: Vec<Span>,
    },
    /// リストの項目（入れ子は `depth` で表す）
    Item {
        depth: u8,
        marker: ItemMarker,
        spans: Vec<Span>,
    },
    Quote {
        spans: Vec<Span>,
    },
    Code {
        text: String,
    },
    /// 表（最初の行が見出し）
    Table {
        rows: Vec<Vec<Vec<Span>>>,
    },
    Rule,
    /// 段落に画像だけがあるとき
    Image {
        url: String,
        alt: String,
    },
}

/// 本文を整形表示のブロックにする。解析できなければ本文をそのまま 1 段落にする
pub fn blocks(content: &str) -> Vec<Block> {
    let display = with_hard_breaks(content);
    let Some(root) = parse_mdast(&display.text) else {
        return vec![Block::Paragraph {
            spans: vec![plain(content)],
        }];
    };
    let mut b = Builder {
        text: &display.text,
        to_source: &|r| display.to_source(r),
        out: Vec::new(),
    };
    if let Some(children) = root.children() {
        for n in children {
            b.block(n, 0);
        }
    }
    b.out
}

/// チェックボックスを切り替えた本文。`marker` が `[ ]` / `[x]` を指していなければ `None`
pub fn toggle_task(content: &str, marker: Range<usize>, checked: bool) -> Option<String> {
    let cur = content.get(marker.clone())?;
    if !matches!(cur, "[ ]" | "[x]" | "[X]") {
        return None;
    }
    let mut out = content.to_string();
    out.replace_range(marker, if checked { "[x]" } else { "[ ]" });
    Some(out)
}

fn plain(s: &str) -> Span {
    Span {
        text: s.to_string(),
        ..Default::default()
    }
}

struct Builder<'a> {
    /// 解析した（表示用に変換した）本文
    text: &'a str,
    to_source: &'a dyn Fn(Range<usize>) -> Option<Range<usize>>,
    out: Vec<Block>,
}

impl Builder<'_> {
    /// 段落。中の画像はそれぞれ画像のブロックにし、前後の文は別の段落に分ける
    /// （画像を改行だけで続けて書くと 1 つの段落になるため。デスクトップの TextView も画像を並べて出す）
    fn paragraph(&mut self, children: &[Node]) {
        let mut rest = children;
        loop {
            let split = rest.iter().position(|n| matches!(n, Node::Image(_)));
            let text = &rest[..split.unwrap_or(rest.len())];
            let spans = inline_spans(text);
            // 画像の前後の改行だけの部分は出さない
            if spans.iter().any(|s| !s.text.trim().is_empty()) {
                self.out.push(Block::Paragraph {
                    spans: trim_breaks(spans),
                });
            }
            let Some(i) = split else { break };
            if let Node::Image(img) = &rest[i] {
                self.out.push(Block::Image {
                    url: img.url.clone(),
                    alt: img.alt.clone(),
                });
            }
            rest = &rest[i + 1..];
        }
    }

    fn block(&mut self, n: &Node, depth: u8) {
        match n {
            Node::Heading(h) => self.out.push(Block::Heading {
                level: h.depth,
                spans: inline_spans(&h.children),
            }),
            Node::Paragraph(p) => self.paragraph(&p.children),
            Node::List(list) => {
                let mut number = list.start.unwrap_or(1);
                for item in &list.children {
                    let Node::ListItem(li) = item else { continue };
                    let marker = match li.checked {
                        Some(checked) => ItemMarker::Task {
                            checked,
                            marker: self.task_marker(item),
                        },
                        None if list.ordered => ItemMarker::Number(number),
                        None => ItemMarker::Bullet,
                    };
                    number += 1;
                    // 項目の文（段落）を 1 つにまとめ、入れ子のリストなどは後に続ける
                    let mut spans = Vec::new();
                    let mut rest = Vec::new();
                    for c in &li.children {
                        match c {
                            Node::Paragraph(p) => {
                                if !spans.is_empty() {
                                    spans.push(plain("\n"));
                                }
                                spans.extend(inline_spans(&p.children));
                            }
                            other => rest.push(other),
                        }
                    }
                    self.out.push(Block::Item {
                        depth,
                        marker,
                        spans,
                    });
                    for c in rest {
                        self.block(c, depth.saturating_add(1));
                    }
                }
            }
            Node::Blockquote(q) => {
                let mut spans = Vec::new();
                for c in &q.children {
                    if !spans.is_empty() {
                        spans.push(plain("\n"));
                    }
                    match c {
                        Node::Paragraph(p) => spans.extend(inline_spans(&p.children)),
                        other => spans.push(plain(&other.to_string())),
                    }
                }
                self.out.push(Block::Quote { spans });
            }
            Node::Code(c) => self.out.push(Block::Code {
                text: c.value.clone(),
            }),
            Node::Math(m) => self.out.push(Block::Code {
                text: m.value.clone(),
            }),
            Node::Table(t) => {
                let rows = t
                    .children
                    .iter()
                    .filter_map(|r| match r {
                        Node::TableRow(row) => Some(
                            row.children
                                .iter()
                                .map(|cell| match cell {
                                    Node::TableCell(c) => inline_spans(&c.children),
                                    _ => Vec::new(),
                                })
                                .collect(),
                        ),
                        _ => None,
                    })
                    .collect();
                self.out.push(Block::Table { rows });
            }
            Node::ThematicBreak(_) => self.out.push(Block::Rule),
            Node::Html(h) => self.out.push(Block::Paragraph {
                spans: vec![plain(&h.value)],
            }),
            // 定義（リンクの参照先）などは表示しない
            Node::Definition(_) | Node::FootnoteDefinition(_) => {}
            other => {
                let s = other.to_string();
                if !s.is_empty() {
                    self.out.push(Block::Paragraph {
                        spans: vec![plain(&s)],
                    });
                }
            }
        }
    }

    /// チェックボックスの項目の `[ ]` の、元の本文での位置
    fn task_marker(&self, item: &Node) -> Option<Range<usize>> {
        let start = item.position()?.start.offset;
        let line = &self.text[start..];
        let line = &line[..line.find('\n').unwrap_or(line.len())];
        let open = line.find('[')?;
        let range = start + open..start + open + 3;
        let found = self.text.get(range.clone())?;
        if !matches!(found, "[ ]" | "[x]" | "[X]") {
            return None;
        }
        (self.to_source)(range)
    }
}

/// 段落などの中身を飾り付きの文字の列にする
/// 先頭と末尾の改行を除く（画像で分けた段落の端に残る改行）
fn trim_breaks(mut spans: Vec<Span>) -> Vec<Span> {
    if let Some(first) = spans.first_mut() {
        first.text = first.text.trim_start_matches('\n').to_string();
    }
    if let Some(last) = spans.last_mut() {
        last.text = last.text.trim_end_matches('\n').to_string();
    }
    spans.retain(|s| !s.text.is_empty());
    spans
}

fn inline_spans(nodes: &[Node]) -> Vec<Span> {
    let mut out = Vec::new();
    for n in nodes {
        inline(n, &Span::default(), &mut out);
    }
    // 隣り合う同じ飾りの文字はまとめる
    let mut merged: Vec<Span> = Vec::new();
    for s in out {
        match merged.last_mut() {
            Some(last)
                if last.bold == s.bold
                    && last.italic == s.italic
                    && last.strike == s.strike
                    && last.code == s.code
                    && last.link == s.link
                    && last.image.is_none()
                    && s.image.is_none() =>
            {
                last.text.push_str(&s.text);
            }
            _ => merged.push(s),
        }
    }
    merged
}

fn inline(n: &Node, style: &Span, out: &mut Vec<Span>) {
    let push = |text: &str, out: &mut Vec<Span>, style: &Span| {
        out.push(Span {
            text: text.to_string(),
            ..style.clone()
        });
    };
    match n {
        Node::Text(t) => push(&t.value, out, style),
        Node::Break(_) => push("\n", out, style),
        Node::InlineCode(c) => push(
            &c.value,
            out,
            &Span {
                code: true,
                ..style.clone()
            },
        ),
        Node::InlineMath(m) => push(
            &m.value,
            out,
            &Span {
                code: true,
                ..style.clone()
            },
        ),
        Node::Html(h) => push(&h.value, out, style),
        // 画像は説明の文字に URL を付けて残す（表のセルでは画像として描く。段落の中の画像は画像のブロックに分ける）
        Node::Image(img) => out.push(Span {
            text: img.alt.clone(),
            image: Some(img.url.clone()),
            ..style.clone()
        }),
        Node::Strong(s) => children(
            &s.children,
            &Span {
                bold: true,
                ..style.clone()
            },
            out,
        ),
        Node::Emphasis(e) => children(
            &e.children,
            &Span {
                italic: true,
                ..style.clone()
            },
            out,
        ),
        Node::Delete(d) => children(
            &d.children,
            &Span {
                strike: true,
                ..style.clone()
            },
            out,
        ),
        Node::Link(l) => children(
            &l.children,
            &Span {
                link: Some(l.url.clone()),
                ..style.clone()
            },
            out,
        ),
        other => match other.children() {
            Some(c) => children(c, style, out),
            None => push(&other.to_string(), out, style),
        },
    }
}

fn children(nodes: &[Node], style: &Span, out: &mut Vec<Span>) {
    for n in nodes {
        inline(n, style, out);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(spans: &[Span]) -> String {
        spans.iter().map(|s| s.text.as_str()).collect()
    }

    #[test]
    fn soft_breaks_are_kept_as_line_breaks() {
        let b = blocks("一行目\n二行目");
        match b.as_slice() {
            [Block::Paragraph { spans }] => assert_eq!(texts(spans), "一行目\n二行目"),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn tasks_point_to_source_markers_and_can_be_toggled() {
        let content = "メモ\n行2\n\n- [ ] 牛乳\n  - [x] パン\n1. 一つ目\n";
        let b = blocks(content);
        let tasks: Vec<_> = b
            .iter()
            .filter_map(|x| match x {
                Block::Item {
                    depth,
                    marker: ItemMarker::Task { checked, marker },
                    spans,
                } => Some((*depth, *checked, marker.clone(), texts(spans))),
                _ => None,
            })
            .collect();
        assert_eq!(tasks.len(), 2);
        let (depth, checked, marker, text) = tasks[0].clone();
        assert_eq!((depth, checked, text.as_str()), (0, false, "牛乳"));
        let marker = marker.unwrap();
        assert_eq!(&content[marker.clone()], "[ ]");
        let toggled = toggle_task(content, marker, true).unwrap();
        assert!(toggled.contains("- [x] 牛乳"));
        assert_eq!((tasks[1].0, tasks[1].1), (1, true));
        assert!(b.contains(&Block::Item {
            depth: 0,
            marker: ItemMarker::Number(1),
            spans: vec![plain("一つ目")],
        }));
    }

    #[test]
    fn toggle_refuses_wrong_range() {
        assert_eq!(toggle_task("abc", 0..3, true), None);
        assert_eq!(toggle_task("ab", 0..3, true), None);
    }

    #[test]
    fn styles_tables_rules_and_images() {
        let id = "0190a1b2-c3d4-7e5f-8a9b-0c1d2e3f4a5b";
        let c = format!(
            "# 見出し\n**太字**と~~消し~~と[リンク](https://e.com)\n\n---\n\n|a|b|\n|-|-|\n|1|2|\n\n![写真](attachment://{id})\n\n```\ncode\n```"
        );
        let b = blocks(&c);
        assert!(matches!(&b[0], Block::Heading { level: 1, .. }));
        let Block::Paragraph { spans } = &b[1] else {
            panic!("{:?}", b[1])
        };
        assert!(spans.iter().any(|s| s.bold && s.text == "太字"));
        assert!(spans.iter().any(|s| s.strike && s.text == "消し"));
        assert!(
            spans
                .iter()
                .any(|s| s.link.as_deref() == Some("https://e.com"))
        );
        assert_eq!(b[2], Block::Rule);
        let Block::Table { rows } = &b[3] else {
            panic!("{:?}", b[3])
        };
        assert_eq!(rows.len(), 2);
        assert_eq!(
            b[4],
            Block::Image {
                url: format!("attachment://{id}"),
                alt: "写真".into()
            }
        );
        assert_eq!(
            b[5],
            Block::Code {
                text: "code".into()
            }
        );
    }

    #[test]
    fn images_in_table_cells_keep_their_url() {
        let b =
            blocks("|写真|説明|\n|-|-|\n|![猫](attachment://a) ![犬](attachment://b)|猫と犬|\n");
        let Block::Table { rows } = &b[0] else {
            panic!("{b:?}")
        };
        let images: Vec<_> = rows[1][0]
            .iter()
            .filter_map(|s| s.image.as_deref().map(|u| (u, s.text.as_str())))
            .collect();
        assert_eq!(
            images,
            vec![("attachment://a", "猫"), ("attachment://b", "犬")]
        );
        assert_eq!(rows[1][1][0].text, "猫と犬");
    }

    #[test]
    fn text_followed_by_dashes_is_a_rule_not_a_heading() {
        let b = blocks("文\n---\n次");
        assert!(b.contains(&Block::Rule), "{b:?}");
    }

    #[test]
    fn images_in_one_paragraph_become_separate_blocks() {
        let a = "attachment://00000000-0000-7000-8000-000000000001";
        let b = "attachment://00000000-0000-7000-8000-000000000002";
        let out = blocks(&format!("前の文\n![a]({a})\n![b]({b})\n後の文\n"));
        let kinds: Vec<String> = out
            .iter()
            .map(|b| match b {
                Block::Paragraph { spans } => {
                    format!(
                        "p:{}",
                        spans.iter().map(|s| s.text.as_str()).collect::<String>()
                    )
                }
                Block::Image { alt, .. } => format!("img:{alt}"),
                other => format!("{other:?}"),
            })
            .collect();
        assert_eq!(kinds, ["p:前の文", "img:a", "img:b", "p:後の文"]);
    }
}
