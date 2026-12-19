//! 付箋を一時的に隠すキー（グローバルなキー。docs/decisions.md D-022）。
//!
//! 設定には `Alt+Q` のような文字で保存し、OS に登録するときに Windows の仮想キーコードや
//! Qt のキーコード（KDE の KGlobalAccel）に変える。

use std::fmt;

/// 既定のキー
pub const DEFAULT_HIDE_HOTKEY: &str = "Alt+Q";

/// 修飾キーと 1 つのキーの組み合わせ
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Hotkey {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    /// Windows キー / Super キー
    pub meta: bool,
    pub key: Key,
}

/// 修飾キー以外のキー
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    /// A〜Z（大文字で持つ）
    Letter(char),
    /// 0〜9
    Digit(char),
    /// F1〜F12
    F(u8),
    Space,
}

impl Key {
    /// 文字（`Q`・`5`・`F5`・`Space`。大文字・小文字は区別しない）から作る
    fn parse(s: &str) -> Option<Key> {
        let s = s.trim();
        let upper = s.to_ascii_uppercase();
        let mut chars = upper.chars();
        if let (Some(c), None) = (chars.next(), chars.next()) {
            return match c {
                'A'..='Z' => Some(Key::Letter(c)),
                '0'..='9' => Some(Key::Digit(c)),
                _ => None,
            };
        }
        if upper == "SPACE" {
            return Some(Key::Space);
        }
        let n: u8 = upper.strip_prefix('F')?.parse().ok()?;
        (1..=12).contains(&n).then_some(Key::F(n))
    }
}

impl fmt::Display for Key {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Key::Letter(c) | Key::Digit(c) => write!(f, "{c}"),
            Key::F(n) => write!(f, "F{n}"),
            Key::Space => write!(f, "Space"),
        }
    }
}

impl Hotkey {
    /// `Alt+Q`・`Ctrl+Shift+F5` の形の文字から作る（大文字・小文字・前後の空白は問わない）
    pub fn parse(s: &str) -> Result<Hotkey, String> {
        let parts: Vec<&str> = s.split('+').map(str::trim).collect();
        let Some((key, mods)) = parts.split_last() else {
            return Err("キーがありません".into());
        };
        let key = Key::parse(key).ok_or_else(|| format!("使えないキーです: {key}"))?;
        let mut hk = Hotkey {
            ctrl: false,
            alt: false,
            shift: false,
            meta: false,
            key,
        };
        for m in mods {
            match m.to_ascii_lowercase().as_str() {
                "ctrl" | "control" => hk.ctrl = true,
                "alt" => hk.alt = true,
                "shift" => hk.shift = true,
                "win" | "super" | "meta" => hk.meta = true,
                other => return Err(format!("使えない修飾キーです: {other}")),
            }
        }
        hk.validate()?;
        Ok(hk)
    }

    /// gpui のキー入力から作る（管理画面でキーを記録するとき）。
    /// `key` は gpui の名前（`q`・`5`・`f5`・`space` など）
    pub fn from_gpui(
        key: &str,
        ctrl: bool,
        alt: bool,
        shift: bool,
        meta: bool,
    ) -> Result<Hotkey, String> {
        let key = Key::parse(key).ok_or_else(|| {
            "このキーは使えません（A〜Z・0〜9・F1〜F12・Space が使えます）".to_string()
        })?;
        let hk = Hotkey {
            ctrl,
            alt,
            shift,
            meta,
            key,
        };
        hk.validate()?;
        Ok(hk)
    }

    /// 普段の入力と紛れないか確かめる（F キー以外は Ctrl・Alt・Win のどれかが要る）
    fn validate(&self) -> Result<(), String> {
        if matches!(self.key, Key::F(_)) || self.ctrl || self.alt || self.meta {
            Ok(())
        } else {
            Err(
                "Ctrl・Alt・Win のどれかと組み合わせてください（F1〜F12 は単独でも使えます）"
                    .into(),
            )
        }
    }

    /// Windows の `RegisterHotKey` の修飾キー（`MOD_NOREPEAT` は呼び出し側で足す）と仮想キーコード
    #[cfg_attr(not(windows), allow(dead_code))]
    pub fn win32(&self) -> (u32, u32) {
        const MOD_ALT: u32 = 0x1;
        const MOD_CONTROL: u32 = 0x2;
        const MOD_SHIFT: u32 = 0x4;
        const MOD_WIN: u32 = 0x8;
        let mut mods = 0;
        if self.alt {
            mods |= MOD_ALT;
        }
        if self.ctrl {
            mods |= MOD_CONTROL;
        }
        if self.shift {
            mods |= MOD_SHIFT;
        }
        if self.meta {
            mods |= MOD_WIN;
        }
        let vk = match self.key {
            // 英字・数字の仮想キーコードは ASCII の大文字・数字と同じ
            Key::Letter(c) | Key::Digit(c) => c as u32,
            // VK_F1 = 0x70
            Key::F(n) => 0x70 + u32::from(n) - 1,
            // VK_SPACE
            Key::Space => 0x20,
        };
        (mods, vk)
    }

    /// Qt のキーコード（修飾キーを含む `QKeyCombination::toCombined()` の値。KDE の KGlobalAccel 用）
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    pub fn qt(&self) -> i32 {
        const SHIFT: i32 = 0x0200_0000;
        const CTRL: i32 = 0x0400_0000;
        const ALT: i32 = 0x0800_0000;
        const META: i32 = 0x1000_0000;
        let mut code = match self.key {
            // Qt::Key_A〜Z・Key_0〜9 は ASCII と同じ
            Key::Letter(c) | Key::Digit(c) => c as i32,
            // Qt::Key_F1 = 0x01000030
            Key::F(n) => 0x0100_0030 + i32::from(n) - 1,
            Key::Space => 0x20,
        };
        if self.shift {
            code |= SHIFT;
        }
        if self.ctrl {
            code |= CTRL;
        }
        if self.alt {
            code |= ALT;
        }
        if self.meta {
            code |= META;
        }
        code
    }
}

impl fmt::Display for Hotkey {
    /// `Ctrl+Alt+Shift+Win+Q` の順で書く（Linux では Win を Super と書く）
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let meta = if cfg!(windows) { "Win" } else { "Super" };
        for (on, name) in [
            (self.ctrl, "Ctrl"),
            (self.alt, "Alt"),
            (self.shift, "Shift"),
            (self.meta, meta),
        ] {
            if on {
                write!(f, "{name}+")?;
            }
        }
        write!(f, "{}", self.key)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_and_formats() {
        let hk = Hotkey::parse(DEFAULT_HIDE_HOTKEY).unwrap();
        assert!(hk.alt && !hk.ctrl && !hk.shift && !hk.meta);
        assert_eq!(hk.key, Key::Letter('Q'));
        assert_eq!(hk.to_string(), "Alt+Q");
        let hk = Hotkey::parse(" shift + ctrl + f5 ").unwrap();
        assert_eq!(hk.to_string(), "Ctrl+Shift+F5");
        assert_eq!(Hotkey::parse("Alt+space").unwrap().key, Key::Space);
        assert_eq!(Hotkey::parse("F12").unwrap().key, Key::F(12));
        // 書いたものを読み直すと同じ
        let s = Hotkey::parse("Win+Alt+7").unwrap().to_string();
        assert_eq!(Hotkey::parse(&s).unwrap().key, Key::Digit('7'));
    }

    #[test]
    fn rejects_bad_keys() {
        assert!(Hotkey::parse("").is_err());
        assert!(Hotkey::parse("Q").is_err(), "修飾キーなしの文字");
        assert!(
            Hotkey::parse("Shift+Q").is_err(),
            "Shift だけでは文字の入力と紛れる"
        );
        assert!(Hotkey::parse("Alt+F13").is_err());
        assert!(Hotkey::parse("Alt+Enter").is_err());
        assert!(Hotkey::parse("Hyper+Q").is_err());
        assert!(Hotkey::from_gpui("escape", false, true, false, false).is_err());
    }

    #[test]
    fn from_gpui_keys() {
        let hk = Hotkey::from_gpui("q", false, true, false, false).unwrap();
        assert_eq!(hk, Hotkey::parse("Alt+Q").unwrap());
        let hk = Hotkey::from_gpui("f3", false, false, false, false).unwrap();
        assert_eq!(hk.to_string(), "F3");
    }

    #[test]
    fn os_codes() {
        let hk = Hotkey::parse("Alt+Q").unwrap();
        assert_eq!(hk.win32(), (0x1, 0x51));
        assert_eq!(hk.qt(), 0x0800_0000 | 0x51);
        let hk = Hotkey::parse("Ctrl+Shift+F1").unwrap();
        assert_eq!(hk.win32(), (0x2 | 0x4, 0x70));
        assert_eq!(hk.qt(), 0x0400_0000 | 0x0200_0000 | 0x0100_0030);
        assert_eq!(Hotkey::parse("Win+Space").unwrap().win32(), (0x8, 0x20));
    }
}
