package com.gskraft.fusen.ui.theme

import androidx.compose.ui.graphics.Color

/**
 * 付箋の表示色（版に保存するのはキーだけ。fusen-core の color.rs）。
 * ライトはデスクトップ（palette.rs）と同じ淡いパステル、ダークは Keep のように暗く彩度を落とした色（D-026）。
 */
object NoteColors {
    private class Entry(val key: String, val label: String, val light: Color, val dark: Color)

    private val entries = listOf(
        Entry("yellow", "黄", Color(0xFFFFF3A8), Color(0xFF635D19)),
        Entry("pink", "ピンク", Color(0xFFFFD1DC), Color(0xFF6C394F)),
        Entry("blue", "青", Color(0xFFCDE7FF), Color(0xFF256377)),
        Entry("green", "緑", Color(0xFFD4F5C9), Color(0xFF345920)),
        Entry("purple", "紫", Color(0xFFE5D4FF), Color(0xFF472E5B)),
        Entry("gray", "灰", Color(0xFFE6E6E6), Color(0xFF3C3F43)),
    )

    /** パレットのキーと表示名（表示順） */
    val keys: List<Pair<String, String>> get() = entries.map { it.key to it.label }

    /** 文字色（デスクトップの palette.rs の TEXT と同じ） */
    private val textLight = Color(0xFF2B2B2B)
    private val textDark = Color(0xFFE8EAED)

    /** キーの背景色。知らないキー（新しい端末で増えた色など）は黄にする */
    fun background(key: String, dark: Boolean): Color {
        val e = entries.firstOrNull { it.key == key } ?: entries.first()
        return if (dark) e.dark else e.light
    }

    fun content(dark: Boolean): Color = if (dark) textDark else textLight
}

/**
 * 端末ごとの色（カードの端末バッジと絞り込みのチップの点。白い文字が読める濃さ）。
 * 端末キーの発行順で割り当てるので、端末が増えても今までの端末の色は変わらない
 */
object DeviceColors {
    private val palette = listOf(
        // 隣り合う色が似ないよう、色相が離れる順に並べる（赤と橙のような近い色を入れない）
        Color(0xFF1E88E5), // 青
        Color(0xFFF57C00), // 橙
        Color(0xFF43A047), // 緑
        Color(0xFF8E24AA), // 紫
        Color(0xFF00897B), // 青緑
        Color(0xFFD81B60), // 赤紫
        Color(0xFF6D4C41), // 茶
        Color(0xFF546E7A), // 青灰
    )

    /** 端末キー → 色。`keys` は全端末の端末キー */
    fun assign(keys: Collection<String>): Map<String, Color> =
        keys.sortedWith(compareBy({ it.length }, { it }))
            .mapIndexed { i, k -> k to palette[i % palette.size] }
            .toMap()

    val unknown = Color(0xFF757575)
}

/** 端末名の頭文字（バッジに出す） */
fun deviceInitial(name: String): String {
    val first = name.trim().firstOrNull() ?: return "?"
    return first.uppercaseChar().toString()
}
