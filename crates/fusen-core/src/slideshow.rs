//! 本文に書くスライドショウの命令の読み取り（D-021）。
//!
//! 書き方（1 行に単独で書く。コードブロックの中などは対象外）:
//!
//! ```text
//! slideshow(添付, 3秒)
//! slideshow(添付:旅行_*.jpg|表紙.png, 5秒)
//! slideshow(nextcloud:/Photos/家族, 10秒, ランダム)
//! slideshow(local:旅行, 1分, 16:9)
//! ```
//!
//! - 1 つ目は場所: `添付`（`attachments`）・`nextcloud:/パス`・`local:別名または絶対パス`
//! - 2 つ目以降は順不同: 時間（`3秒` / `3s` / `3` / `1分` / `1m`。既定 5 秒）・`ランダム`（`random`）・縦横比（`4:3` など。既定 4:3）
//! - 全角の括弧・読点・コロンも受け付ける（日本語入力のまま書けるように）
//!
//! ほかに、添付の絞り込みに使うワイルドカード（[`matches_pattern`]）と、
//! 表示の順番に使う名前の自然順（[`natural_cmp`]）を置く。

use std::cmp::Ordering;
use std::fmt;
use std::ops::Range;

use markdown::mdast::Node;

/// 命令の名前（大文字・小文字は区別しない）
const KEYWORD: &str = "slideshow";
/// 時間を省略したときの切り替えの間隔（秒）
pub const DEFAULT_INTERVAL_SECS: u32 = 5;
/// 切り替えの間隔の上限（秒）。間違えて極端な値を書いたときのため
pub const MAX_INTERVAL_SECS: u32 = 24 * 60 * 60;
/// 縦横比を省略したときの値
pub const DEFAULT_ASPECT: (u32, u32) = (4, 3);
/// 一覧などに出す名前（命令の行しかない付箋）
pub const SLIDESHOW_TITLE: &str = "スライドショウ";

/// 本文の中の 1 つのスライドショウの命令
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SlideshowLine {
    /// 元の本文での命令の範囲（行の前後の空白と改行は含まない）
    pub range: Range<usize>,
    /// 命令の文字（`range` の部分）。端末ごとに「続きから」を覚えるときの鍵にも使う
    pub text: String,
    /// 読み取った結果
    pub parsed: Result<Slideshow, SlideshowError>,
}

/// 読み取ったスライドショウの指定
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Slideshow {
    pub source: SlideSource,
    /// 切り替えの間隔（秒）
    pub interval_secs: u32,
    /// ランダムな順番にするか（しなければ名前の自然順）
    pub random: bool,
    /// 表示の枠の縦横比（幅, 高さ）
    pub aspect: (u32, u32),
}

/// 画像の出どころ
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SlideSource {
    /// この付箋の画像の添付。`patterns` が空ならすべて、あればどれかに合うものだけ
    Attachments { patterns: Vec<String> },
    /// Nextcloud のフォルダ（`/` で始まり、末尾に `/` を付けない。最上位は `/`）
    Nextcloud { path: String },
    /// ローカルフォルダ。端末ごとに登録した別名か、その PC の絶対パス
    Local { name: String },
}

/// 命令の書き間違い
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SlideshowError {
    /// 閉じ括弧がない
    MissingCloseParen,
    /// 括弧の中が空
    MissingSource,
    /// 場所が分からない
    UnknownSource(String),
    /// `nextcloud:` / `local:` の後が空
    EmptyLocation(&'static str),
    /// `添付:` の後に絞り込みがない
    EmptyPattern,
    /// 時間が読めない・範囲の外
    BadInterval(String),
    /// 縦横比が読めない
    BadAspect(String),
    /// 知らない指定
    UnknownOption(String),
    /// 同じ種類の指定が 2 つある
    Duplicate(&'static str),
}

impl fmt::Display for SlideshowError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingCloseParen => {
                write!(f, "閉じ括弧 ) がありません（例: slideshow(添付, 3秒)）")
            }
            Self::MissingSource => write!(
                f,
                "場所を書いてください（添付・nextcloud:/パス・local:名前）"
            ),
            Self::UnknownSource(s) => write!(
                f,
                "場所が分かりません: {s}（添付・nextcloud:/パス・local:名前 のどれか）"
            ),
            Self::EmptyLocation(kind) => write!(f, "{kind}: の後にフォルダを書いてください"),
            Self::EmptyPattern => {
                write!(f, "添付: の後にファイル名かワイルドカードを書いてください")
            }
            Self::BadInterval(s) => write!(
                f,
                "時間が読めません: {s}（例: 3秒・3s・1分。1 秒以上 24 時間以下）"
            ),
            Self::BadAspect(s) => write!(f, "縦横比が読めません: {s}（例: 4:3・16:9）"),
            Self::UnknownOption(s) => write!(
                f,
                "分からない指定です: {s}（時間・ランダム・縦横比 が書けます）"
            ),
            Self::Duplicate(kind) => write!(f, "{kind}が 2 つ書かれています"),
        }
    }
}

impl std::error::Error for SlideshowError {}

/// 本文の中のスライドショウの命令を、現れた順に返す。
///
/// 段落の中で 1 行に単独で書かれたものだけを拾う（コードブロック・表・見出し・行内コードの中や、
/// 文の途中に書いたものは対象外）。リストの項目や引用の中でも、その段落の行に単独で書けば拾う。
/// 書き間違いの命令も `parsed` を `Err` にして返す。
pub fn parse_slideshows(content: &str) -> Vec<SlideshowLine> {
    let Some(root) = crate::markdown::parse_mdast(content) else {
        return Vec::new();
    };
    let mut paragraphs = Vec::new();
    collect_paragraphs(&root, &mut paragraphs);

    let mut out = Vec::new();
    for para in paragraphs {
        let Some(slice) = content.get(para.clone()) else {
            continue;
        };
        let mut line_start = para.start;
        for line in slice.split_inclusive('\n') {
            let body = line.trim_end_matches(['\n', '\r']);
            let lead = body.len() - body.trim_start().len();
            let trimmed = body.trim();
            if let Some(inner) = directive_inner(trimmed) {
                let start = line_start + lead;
                out.push(SlideshowLine {
                    range: start..start + trimmed.len(),
                    text: trimmed.to_string(),
                    parsed: inner.and_then(parse_args),
                });
            }
            line_start += line.len();
        }
    }
    out
}

/// 1 行がスライドショウの命令の形をしているか（中身が正しいかは見ない）。
/// Markdown として解析しないので、一覧の名前を作るときなどの簡単な判定に使う
pub fn is_directive_line(line: &str) -> bool {
    directive_inner(line.trim()).is_some()
}

/// 段落の範囲を集める
fn collect_paragraphs(node: &Node, out: &mut Vec<Range<usize>>) {
    if let Node::Paragraph(p) = node {
        if let Some(pos) = &p.position {
            out.push(pos.start.offset..pos.end.offset);
        }
        return;
    }
    if let Some(children) = node.children() {
        for child in children {
            collect_paragraphs(child, out);
        }
    }
}

/// `slideshow(...)` の括弧の中を返す。命令の形でなければ `None`。
///
/// `slideshow(` で始まるのに行のどこにも閉じ括弧がなければ、書き忘れとして `Err` を返す
/// （何も表示されないと原因に気づきにくいため）。閉じ括弧の後ろに文字が続く行は、
/// 文の一部とみなして命令として扱わない。
fn directive_inner(trimmed: &str) -> Option<Result<&str, SlideshowError>> {
    let head = trimmed.get(..KEYWORD.len())?;
    if !head.eq_ignore_ascii_case(KEYWORD) {
        return None;
    }
    let rest = trimmed[KEYWORD.len()..].trim_start();
    let rest = rest.strip_prefix('(').or_else(|| rest.strip_prefix('（'))?;
    if let Some(inner) = rest.strip_suffix(')').or_else(|| rest.strip_suffix('）')) {
        return Some(Ok(inner));
    }
    if rest.contains([')', '）']) {
        return None;
    }
    Some(Err(SlideshowError::MissingCloseParen))
}

/// 括弧の中を読み取る
fn parse_args(inner: &str) -> Result<Slideshow, SlideshowError> {
    let mut args = inner.split([',', '、', '，']).map(str::trim);
    let source = match args.next() {
        Some(s) if !s.is_empty() => parse_source(s)?,
        _ => return Err(SlideshowError::MissingSource),
    };
    let mut interval = None;
    let mut random = false;
    let mut aspect = None;
    for arg in args.filter(|a| !a.is_empty()) {
        let lower = arg.to_lowercase();
        if lower == "random" || arg == "ランダム" {
            if random {
                return Err(SlideshowError::Duplicate("ランダム"));
            }
            random = true;
        } else if let Some(a) = parse_aspect(arg)? {
            if aspect.replace(a).is_some() {
                return Err(SlideshowError::Duplicate("縦横比"));
            }
        } else if let Some(secs) = parse_interval(arg)? {
            if interval.replace(secs).is_some() {
                return Err(SlideshowError::Duplicate("時間"));
            }
        } else {
            return Err(SlideshowError::UnknownOption(arg.to_string()));
        }
    }
    Ok(Slideshow {
        source,
        interval_secs: interval.unwrap_or(DEFAULT_INTERVAL_SECS),
        random,
        aspect: aspect.unwrap_or(DEFAULT_ASPECT),
    })
}

/// 場所を読み取る
fn parse_source(s: &str) -> Result<SlideSource, SlideshowError> {
    let (kind, rest) = match s.find([':', '：']) {
        Some(i) => {
            let colon = s[i..].chars().next().map_or(1, char::len_utf8);
            (s[..i].trim(), Some(s[i + colon..].trim()))
        }
        None => (s.trim(), None),
    };
    let kind_lower = kind.to_lowercase();
    match kind_lower.as_str() {
        "添付" | "attachments" | "attachment" => {
            let patterns = match rest {
                None => Vec::new(),
                Some(r) => {
                    let p: Vec<String> = r
                        .split(['|', '｜'])
                        .map(str::trim)
                        .filter(|p| !p.is_empty())
                        .map(str::to_string)
                        .collect();
                    if p.is_empty() {
                        return Err(SlideshowError::EmptyPattern);
                    }
                    p
                }
            };
            Ok(SlideSource::Attachments { patterns })
        }
        "nextcloud" => {
            let r = rest.unwrap_or_default().trim_matches('/');
            // 最上位のフォルダは `nextcloud:/` と書く
            if rest.is_none_or(|r| r.is_empty()) {
                return Err(SlideshowError::EmptyLocation("nextcloud"));
            }
            Ok(SlideSource::Nextcloud {
                path: format!("/{r}"),
            })
        }
        "local" => match rest {
            Some(r) if !r.is_empty() => Ok(SlideSource::Local {
                name: r.to_string(),
            }),
            _ => Err(SlideshowError::EmptyLocation("local")),
        },
        _ => Err(SlideshowError::UnknownSource(s.to_string())),
    }
}

/// 時間を秒で読み取る。時間の形でなければ `None`、時間の形だが範囲の外なら `Err`
fn parse_interval(arg: &str) -> Result<Option<u32>, SlideshowError> {
    let s = to_ascii_digits(arg).to_lowercase();
    let digits_end = s.find(|c: char| !c.is_ascii_digit()).unwrap_or(s.len());
    if digits_end == 0 {
        return Ok(None);
    }
    let unit = s[digits_end..].trim();
    let mul = match unit {
        "" | "s" | "sec" | "秒" => 1,
        "m" | "min" | "分" => 60,
        _ => return Ok(None),
    };
    let bad = || SlideshowError::BadInterval(arg.to_string());
    let n: u32 = s[..digits_end].parse().map_err(|_| bad())?;
    let secs = n.checked_mul(mul).ok_or_else(bad)?;
    if !(1..=MAX_INTERVAL_SECS).contains(&secs) {
        return Err(bad());
    }
    Ok(Some(secs))
}

/// 縦横比を読み取る。`W:H` の形でなければ `None`、形だが 0 などなら `Err`
fn parse_aspect(arg: &str) -> Result<Option<(u32, u32)>, SlideshowError> {
    let s = to_ascii_digits(arg);
    let Some((w, h)) = s.split_once([':', '：']) else {
        return Ok(None);
    };
    let (w, h) = (w.trim(), h.trim());
    let is_num = |x: &str| !x.is_empty() && x.chars().all(|c| c.is_ascii_digit());
    if !is_num(w) || !is_num(h) {
        return Ok(None);
    }
    let bad = || SlideshowError::BadAspect(arg.to_string());
    let (w, h): (u32, u32) = (w.parse().map_err(|_| bad())?, h.parse().map_err(|_| bad())?);
    if w == 0 || h == 0 || w > 100 || h > 100 {
        return Err(bad());
    }
    Ok(Some((w, h)))
}

/// 全角数字を半角にする
fn to_ascii_digits(s: &str) -> String {
    s.chars().map(fullwidth_digit_to_ascii).collect()
}

fn fullwidth_digit_to_ascii(c: char) -> char {
    match c {
        '０'..='９' => char::from_u32(c as u32 - '０' as u32 + '0' as u32).unwrap_or(c),
        _ => c,
    }
}

/// ファイル名がワイルドカード（`*` は 0 文字以上、`?` は 1 文字）に合うか。大文字・小文字は区別しない
pub fn matches_pattern(pattern: &str, name: &str) -> bool {
    let p: Vec<char> = pattern.to_lowercase().chars().collect();
    let n: Vec<char> = name.to_lowercase().chars().collect();
    // 最後の `*` の位置からやり直す、よくある貪欲な照合
    let (mut pi, mut ni) = (0, 0);
    let mut star: Option<(usize, usize)> = None;
    while ni < n.len() {
        if pi < p.len() && (p[pi] == '?' || p[pi] == n[ni]) {
            pi += 1;
            ni += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star = Some((pi, ni));
            pi += 1;
        } else if let Some((sp, sn)) = star {
            pi = sp + 1;
            ni = sn + 1;
            star = Some((sp, sn + 1));
        } else {
            return false;
        }
    }
    p[pi..].iter().all(|c| *c == '*')
}

/// 名前の自然順の比較（`画像1 < 画像2 < 画像10`）。
///
/// 数字の並びは数として比べる（全角数字も数として扱う）。それ以外は大文字・小文字を区別せずに比べ、
/// 同じなら元の文字で比べる（順番を決まったものにするため）。
pub fn natural_cmp(a: &str, b: &str) -> Ordering {
    let ka = natural_key(a);
    let kb = natural_key(b);
    ka.cmp(&kb).then_with(|| a.cmp(b))
}

/// 自然順の比較に使う区切り
#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Chunk {
    // 数は文字より前に並べる（`1.jpg` < `a.jpg`）。先頭の 0 を落とした桁数 → 数字の順で比べる
    Num(usize, String),
    Text(String),
}

fn natural_key(s: &str) -> Vec<Chunk> {
    let mut out = Vec::new();
    let mut num = String::new();
    let mut text = String::new();
    for c in s.chars().map(fullwidth_digit_to_ascii) {
        if c.is_ascii_digit() {
            if !text.is_empty() {
                out.push(Chunk::Text(std::mem::take(&mut text)));
            }
            num.push(c);
        } else {
            if !num.is_empty() {
                out.push(num_chunk(std::mem::take(&mut num)));
            }
            text.extend(c.to_lowercase());
        }
    }
    if !num.is_empty() {
        out.push(num_chunk(num));
    }
    if !text.is_empty() {
        out.push(Chunk::Text(text));
    }
    out
}

fn num_chunk(digits: String) -> Chunk {
    let trimmed = digits.trim_start_matches('0').to_string();
    Chunk::Num(trimmed.len(), trimmed)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn one(content: &str) -> Result<Slideshow, SlideshowError> {
        let lines = parse_slideshows(content);
        assert_eq!(lines.len(), 1, "{content:?}");
        lines.into_iter().next().map(|l| l.parsed).unwrap()
    }

    fn attachments(patterns: &[&str]) -> SlideSource {
        SlideSource::Attachments {
            patterns: patterns.iter().map(|p| p.to_string()).collect(),
        }
    }

    #[test]
    fn parses_sources() {
        assert_eq!(one("slideshow(添付)").unwrap().source, attachments(&[]));
        assert_eq!(
            one("slideshow(attachments)").unwrap().source,
            attachments(&[])
        );
        assert_eq!(
            one("slideshow(添付:旅行_*.jpg | 表紙.png)").unwrap().source,
            attachments(&["旅行_*.jpg", "表紙.png"])
        );
        assert_eq!(
            one("slideshow(nextcloud:/Photos/家族/)").unwrap().source,
            SlideSource::Nextcloud {
                path: "/Photos/家族".into()
            }
        );
        assert_eq!(
            one("slideshow(Nextcloud:Photos)").unwrap().source,
            SlideSource::Nextcloud {
                path: "/Photos".into()
            }
        );
        assert_eq!(
            one("slideshow(nextcloud:/)").unwrap().source,
            SlideSource::Nextcloud { path: "/".into() }
        );
        assert_eq!(
            one("slideshow(local:旅行)").unwrap().source,
            SlideSource::Local {
                name: "旅行".into()
            }
        );
        // Windows のパス（ドライブの `:` は場所の区切りに使わない）
        assert_eq!(
            one(r"slideshow(local:D:\写真\旅行)").unwrap().source,
            SlideSource::Local {
                name: r"D:\写真\旅行".into()
            }
        );
    }

    #[test]
    fn parses_options_in_any_order() {
        let s = one("slideshow(添付)").unwrap();
        assert_eq!(
            (s.interval_secs, s.random, s.aspect),
            (DEFAULT_INTERVAL_SECS, false, DEFAULT_ASPECT)
        );
        let s = one("slideshow(添付, 16:9, ランダム, 3秒)").unwrap();
        assert_eq!((s.interval_secs, s.random, s.aspect), (3, true, (16, 9)));
        for (arg, secs) in [
            ("3", 3),
            ("3s", 3),
            ("3 秒", 3),
            ("３秒", 3),
            ("1分", 60),
            ("2m", 120),
            ("1min", 60),
        ] {
            assert_eq!(
                one(&format!("slideshow(添付, {arg})"))
                    .unwrap()
                    .interval_secs,
                secs,
                "{arg}"
            );
        }
        assert!(one("slideshow(添付, Random)").unwrap().random);
    }

    #[test]
    fn accepts_fullwidth_punctuation() {
        // 命令の名前は半角だけ
        assert!(parse_slideshows("ＳＬＩＤＥＳＨＯＷ（添付）").is_empty());
        let s = one("Slideshow（添付：*.jpg、５秒、ランダム、４：３）").unwrap();
        assert_eq!(s.source, attachments(&["*.jpg"]));
        assert_eq!((s.interval_secs, s.random, s.aspect), (5, true, (4, 3)));
    }

    #[test]
    fn reports_mistakes() {
        assert_eq!(one("slideshow()"), Err(SlideshowError::MissingSource));
        assert!(matches!(
            one("slideshow(写真)"),
            Err(SlideshowError::UnknownSource(_))
        ));
        assert_eq!(
            one("slideshow(local:)"),
            Err(SlideshowError::EmptyLocation("local"))
        );
        assert_eq!(
            one("slideshow(nextcloud)"),
            Err(SlideshowError::EmptyLocation("nextcloud"))
        );
        assert_eq!(one("slideshow(添付:)"), Err(SlideshowError::EmptyPattern));
        for bad in ["0秒", "3時間", "99999分"] {
            let r = one(&format!("slideshow(添付, {bad})"));
            assert!(
                matches!(
                    r,
                    Err(SlideshowError::BadInterval(_) | SlideshowError::UnknownOption(_))
                ),
                "{bad}: {r:?}"
            );
        }
        assert!(matches!(
            one("slideshow(添付, 0:3)"),
            Err(SlideshowError::BadAspect(_))
        ));
        assert!(matches!(
            one("slideshow(添付, ゆっくり)"),
            Err(SlideshowError::UnknownOption(_))
        ));
        assert_eq!(
            one("slideshow(添付, 3秒, 5秒)"),
            Err(SlideshowError::Duplicate("時間"))
        );
        // 理由は日本語で読める
        assert!(SlideshowError::MissingSource.to_string().contains("場所"));
    }

    #[test]
    fn finds_only_standalone_lines_outside_code() {
        let content = "メモ\n\n  slideshow(添付, 3秒)  \n文の途中の slideshow(添付) は無視\n\n```\nslideshow(添付)\n```\n\n`slideshow(添付)`\n\n# slideshow(添付)\n\n| slideshow(添付) |\n|---|\n\n- slideshow(nextcloud:/a)\n\n> slideshow(local:b)\n\n説明\nslideshow(local:旅行)\n続き";
        let lines = parse_slideshows(content);
        let texts: Vec<&str> = lines.iter().map(|l| l.text.as_str()).collect();
        assert_eq!(
            texts,
            [
                "slideshow(添付, 3秒)",
                "slideshow(nextcloud:/a)",
                "slideshow(local:b)",
                "slideshow(local:旅行)"
            ]
        );
        // 範囲は元の本文の命令の部分を指す
        for l in &lines {
            assert_eq!(&content[l.range.clone()], l.text);
        }
        assert!(parse_slideshows("").is_empty());
        assert!(parse_slideshows("slideshow").is_empty());
        assert!(parse_slideshows("slideshow(添付) です").is_empty());
        // 閉じ括弧の書き忘れは書き間違いとして拾う（全角の開き括弧でも）
        for text in ["slideshow(local:画像, 5秒", "slideshow（添付、3秒"] {
            let lines = parse_slideshows(text);
            assert_eq!(lines.len(), 1, "{text}");
            assert_eq!(lines[0].text, text);
            assert_eq!(lines[0].parsed, Err(SlideshowError::MissingCloseParen));
        }
    }

    #[test]
    fn directive_line_check() {
        assert!(is_directive_line("  slideshow(添付)"));
        assert!(is_directive_line("slideshow（なんでも）"));
        assert!(is_directive_line("slideshow(閉じ忘れ"));
        assert!(!is_directive_line("slideshows(添付)"));
        assert!(!is_directive_line("メモ"));
    }

    #[test]
    fn wildcard_patterns() {
        assert!(matches_pattern("*.jpg", "旅行.JPG"));
        assert!(matches_pattern("旅行_*", "旅行_01.png"));
        assert!(matches_pattern("a?c.png", "abc.png"));
        assert!(!matches_pattern("a?c.png", "ac.png"));
        assert!(matches_pattern("表紙.png", "表紙.png"));
        assert!(!matches_pattern("表紙.png", "表紙.png.bak"));
        assert!(matches_pattern("*a*b*", "xxaxxbxx"));
        assert!(!matches_pattern("*a*b", "xxaxxbxxc"));
        assert!(matches_pattern("*", ""));
    }

    #[test]
    fn natural_order() {
        let mut names = vec![
            "画像10.jpg",
            "画像2.jpg",
            "画像1.jpg",
            "画像０３.jpg",
            "b.jpg",
            "A.jpg",
            "1.jpg",
            "画像02.jpg",
        ];
        names.sort_by(|a, b| natural_cmp(a, b));
        assert_eq!(
            names,
            [
                "1.jpg",
                "A.jpg",
                "b.jpg",
                "画像1.jpg",
                "画像02.jpg",
                "画像2.jpg",
                "画像０３.jpg",
                "画像10.jpg"
            ]
        );
        assert_eq!(natural_cmp("x", "x"), Ordering::Equal);
    }
}
