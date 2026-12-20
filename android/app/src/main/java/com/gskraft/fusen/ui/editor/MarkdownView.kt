package com.gskraft.fusen.ui.editor

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.IntrinsicSize
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.LinkAnnotation
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextLinkStyles
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.platform.LocalWindowInfo
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextDecoration
import androidx.compose.ui.text.withLink
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.gskraft.fusen.R
import com.gskraft.fusen.ffi.MdBlock
import com.gskraft.fusen.ffi.MdMarker
import com.gskraft.fusen.ffi.MdSpan

/**
 * 本文の整形表示（core の doc.rs が作ったブロックを並べる。D-027）。
 * チェックボックスを押すと [onToggleTask]（元の本文での `[ ]` の位置）を呼ぶ
 */
@Composable
fun MarkdownView(
    blocks: List<MdBlock>,
    fg: Color,
    onToggleTask: (start: ULong, end: ULong, checked: Boolean) -> Unit,
    modifier: Modifier = Modifier,
    /** 画像をタップした（`attachment://` の URL） */
    onImageClick: ((String) -> Unit)? = null,
    /** 画像を長押しした（`attachment://` の URL） */
    onImageLongClick: ((String) -> Unit)? = null,
) {
    val body = MaterialTheme.typography.bodyLarge.copy(color = fg)
    val link = MaterialTheme.colorScheme.primary
    Column(modifier, verticalArrangement = Arrangement.spacedBy(6.dp)) {
        blocks.forEach { b ->
            when (b) {
                is MdBlock.Heading -> Text(
                    spansText(b.spans, link),
                    style = when (b.level.toInt()) {
                        1 -> MaterialTheme.typography.headlineSmall
                        2 -> MaterialTheme.typography.titleLarge
                        else -> MaterialTheme.typography.titleMedium
                    }.copy(color = fg, fontWeight = FontWeight.Bold),
                )
                is MdBlock.Paragraph -> Text(spansText(b.spans, link), style = body)
                is MdBlock.Item -> ListItem(b, body, fg, link, onToggleTask)
                is MdBlock.Quote -> Row(Modifier.height(IntrinsicSize.Min)) {
                    Spacer(
                        Modifier.width(3.dp).fillMaxHeight().background(fg.copy(alpha = 0.4f)),
                    )
                    Spacer(Modifier.width(8.dp))
                    Text(spansText(b.spans, link), style = body.copy(color = fg.copy(alpha = 0.8f)))
                }
                is MdBlock.Code -> Text(
                    b.text,
                    style = body.copy(fontFamily = FontFamily.Monospace, fontSize = 14.sp),
                    modifier = Modifier
                        .fillMaxWidth()
                        .clip(RoundedCornerShape(6.dp))
                        .background(fg.copy(alpha = 0.08f))
                        .horizontalScroll(rememberScrollState())
                        .padding(8.dp),
                )
                is MdBlock.Table -> Table(b.rows, body, fg, link, onImageClick, onImageLongClick)
                MdBlock.Rule -> HorizontalDivider(color = fg.copy(alpha = 0.35f))
                is MdBlock.Image -> AttachmentImage(
                    b.url,
                    b.alt,
                    imageMaxPx(),
                    fg,
                    onClick = onImageClick?.let { f -> { f(b.url) } },
                    onLongClick = onImageLongClick?.let { f -> { f(b.url) } },
                )
            }
        }
    }
}

/** 本文の画像の縮小の上限（画面の幅のピクセル。大きな写真をそのまま持たない） */
@Composable
private fun imageMaxPx(): Int {
    val w = LocalWindowInfo.current.containerSize.width
    return w.coerceIn(480, 2048)
}

@Composable
private fun ListItem(
    b: MdBlock.Item,
    body: TextStyle,
    fg: Color,
    link: Color,
    onToggleTask: (ULong, ULong, Boolean) -> Unit,
) {
    Row(Modifier.padding(start = (b.depth.toInt() * 20).dp), verticalAlignment = Alignment.Top) {
        when (val m = b.marker) {
            MdMarker.Bullet -> Text("•", style = body, modifier = Modifier.width(20.dp))
            is MdMarker.Number -> Text("${m.n}.", style = body, modifier = Modifier.widthIn(min = 20.dp))
            is MdMarker.Task -> {
                val start = m.markerStart
                val end = m.markerEnd
                Icon(
                    painterResource(if (m.checked) R.drawable.ic_check_box else R.drawable.ic_check_box_outline_blank),
                    contentDescription = if (m.checked) "済み" else "未完了",
                    tint = fg.copy(alpha = 0.8f),
                    modifier = Modifier
                        .padding(top = 1.dp, end = 6.dp)
                        .size(22.dp)
                        .clip(RoundedCornerShape(4.dp))
                        .clickable(enabled = start != null && end != null) {
                            if (start != null && end != null) onToggleTask(start, end, !m.checked)
                        },
                )
            }
        }
        val checked = (b.marker as? MdMarker.Task)?.checked == true
        Text(
            spansText(b.spans, link),
            style = if (checked) {
                body.copy(color = fg.copy(alpha = 0.6f), textDecoration = TextDecoration.LineThrough)
            } else {
                body
            },
        )
    }
}

/** 表のセルの中身の一続き（文字の列か、画像 1 枚） */
private sealed interface CellPart {
    data class Words(val spans: List<MdSpan>) : CellPart
    data class Picture(val url: String, val alt: String) : CellPart
}

/** セルの飾り付きの文字の列を、文字と画像に分ける（画像の間の空白だけの文字は捨てる） */
private fun cellParts(cell: List<MdSpan>): List<CellPart> {
    val parts = mutableListOf<CellPart>()
    var words = mutableListOf<MdSpan>()
    fun flush() {
        if (words.any { it.text.isNotBlank() }) parts += CellPart.Words(words)
        words = mutableListOf()
    }
    cell.forEach { s ->
        val url = s.image
        if (url == null) {
            words += s
        } else {
            flush()
            parts += CellPart.Picture(url, s.text)
        }
    }
    flush()
    return parts
}

/**
 * 表。背景は塗らない（付箋の色のまま）。
 * 画像を含む表は付箋の幅いっぱいに列を等分し、セルの中に画像を描く（縦横比を保ってセルの幅いっぱい）。文字だけの表は横にスクロールする。
 * セルの中身は文字も画像も縦横とも中央に置く
 */
@Composable
private fun Table(
    rows: List<List<List<MdSpan>>>,
    body: TextStyle,
    fg: Color,
    link: Color,
    onImageClick: ((String) -> Unit)?,
    onImageLongClick: ((String) -> Unit)?,
) {
    val border = fg.copy(alpha = 0.35f)
    val hasImage = rows.any { r -> r.any { c -> c.any { it.image != null } } }
    val columns = rows.maxOfOrNull { it.size } ?: 0
    val maxPx = imageMaxPx()
    Column(
        (if (hasImage) Modifier.fillMaxWidth() else Modifier.horizontalScroll(rememberScrollState()))
            .border(1.dp, border, RoundedCornerShape(4.dp)),
    ) {
        rows.forEachIndexed { i, row ->
            Row((if (hasImage) Modifier.fillMaxWidth() else Modifier).height(IntrinsicSize.Min)) {
                // 画像を含む表は、足りないセルも空で描いて列をそろえる
                for (c in 0 until if (hasImage) columns else row.size) {
                    val cell = row.getOrElse(c) { emptyList() }
                    val width = if (hasImage) Modifier.weight(1f) else Modifier.widthIn(min = 64.dp, max = 240.dp)
                    Column(
                        width
                            .fillMaxHeight()
                            .border(0.5.dp, border)
                            .padding(horizontal = 8.dp, vertical = 4.dp),
                        // 文字も画像もセルの中央に置く（左・右揃えは使わない。D-031）
                        verticalArrangement = Arrangement.spacedBy(4.dp, Alignment.CenterVertically),
                        horizontalAlignment = Alignment.CenterHorizontally,
                    ) {
                        cellParts(cell).forEach { part ->
                            when (part) {
                                is CellPart.Words -> Text(
                                    spansText(part.spans, link),
                                    style = (if (i == 0) body.copy(fontWeight = FontWeight.Bold) else body)
                                        .copy(textAlign = TextAlign.Center),
                                )
                                is CellPart.Picture -> AttachmentImage(
                                    part.url,
                                    part.alt,
                                    maxPx,
                                    fg,
                                    onClick = onImageClick?.let { f -> { f(part.url) } },
                                    onLongClick = onImageLongClick?.let { f -> { f(part.url) } },
                                )
                            }
                        }
                    }
                }
            }
        }
    }
}

/** 飾り付きの文字の列を AnnotatedString にする（リンクはタップで開く） */
fun spansText(spans: List<MdSpan>, linkColor: Color): AnnotatedString = buildAnnotatedString {
    spans.forEach { s ->
        val style = SpanStyle(
            fontWeight = if (s.bold) FontWeight.Bold else null,
            fontStyle = if (s.italic) FontStyle.Italic else null,
            textDecoration = if (s.strike) TextDecoration.LineThrough else null,
            fontFamily = if (s.code) FontFamily.Monospace else null,
            background = if (s.code) Color(0x22808080) else Color.Unspecified,
        )
        val url = s.link
        if (url != null && (url.startsWith("http://") || url.startsWith("https://"))) {
            withLink(
                LinkAnnotation.Url(
                    url,
                    TextLinkStyles(SpanStyle(color = linkColor, textDecoration = TextDecoration.Underline)),
                ),
            ) { withStyle(style) { append(s.text) } }
        } else {
            withStyle(style) { append(s.text) }
        }
    }
}
