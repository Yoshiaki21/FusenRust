package com.gskraft.fusen.ui.notes

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Card
import androidx.compose.material3.CardDefaults
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextDecoration
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.gskraft.fusen.R
import com.gskraft.fusen.ffi.CardLine
import com.gskraft.fusen.ffi.LineKind
import com.gskraft.fusen.ffi.NoteSummary
import com.gskraft.fusen.ui.editor.AttachmentImage
import com.gskraft.fusen.ui.theme.DeviceColors
import com.gskraft.fusen.ui.theme.LocalDarkTheme
import com.gskraft.fusen.ui.theme.NoteColors
import com.gskraft.fusen.ui.theme.deviceInitial

/** 端末バッジに出す端末（名前と色） */
data class DeviceBadge(val name: String, val color: Color)

/** カードに出す端末バッジの数（超えたら「+n」） */
private const val MAX_BADGES = 4

/** 一覧の 1 枚（docs/android-spec.md 7.2 のカード） */
/** カードの画像の縮小の上限（ピクセル） */
private const val CARD_IMAGE_PX = 720

@Composable
fun NoteCard(
    note: NoteSummary,
    badges: Map<String, DeviceBadge>,
    maxLines: Int,
    modifier: Modifier = Modifier,
    selected: Boolean = false,
    onClick: (() -> Unit)? = null,
    onLongClick: (() -> Unit)? = null,
) {
    val dark = LocalDarkTheme.current
    val fg = NoteColors.content(dark)
    val shape = RoundedCornerShape(12.dp)
    Card(
        modifier = modifier
            .fillMaxWidth()
            .clip(shape)
            .then(
                if (onClick != null || onLongClick != null) {
                    Modifier.combinedClickable(onClick = { onClick?.invoke() }, onLongClick = onLongClick)
                } else {
                    Modifier
                },
            )
            .then(
                if (selected) Modifier.border(3.dp, MaterialTheme.colorScheme.primary, shape) else Modifier,
            ),
        shape = shape,
        colors = CardDefaults.cardColors(
            containerColor = NoteColors.background(note.color, dark),
            contentColor = fg,
        ),
    ) {
        // 本文の最初の画像（カードの上部に切り抜いて出す。docs/android-spec.md 7.2）
        note.firstImage?.let { id ->
            AttachmentImage("attachment://$id", "", CARD_IMAGE_PX, fg, crop = true, height = 140.dp)
        }
        Column(Modifier.padding(12.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
            if (note.title.isNotEmpty() || note.conflict) {
                Row(verticalAlignment = Alignment.Top) {
                    Text(
                        note.title,
                        style = MaterialTheme.typography.titleSmall,
                        fontWeight = FontWeight.Bold,
                        maxLines = 2,
                        overflow = TextOverflow.Ellipsis,
                        modifier = Modifier.weight(1f),
                    )
                    if (note.conflict) {
                        Icon(
                            painterResource(R.drawable.ic_warning),
                            contentDescription = "競合あり",
                            tint = MaterialTheme.colorScheme.error,
                            modifier = Modifier.size(18.dp),
                        )
                    }
                }
            }
            if (note.lines.isEmpty() && note.title.isEmpty()) {
                Text(
                    note.displayTitle,
                    style = MaterialTheme.typography.bodyMedium,
                    color = fg.copy(alpha = 0.6f),
                )
            }
            note.lines.take(maxLines).forEach { CardLineText(it, fg) }
            if (note.attachmentCount > 0u || note.deviceKeys.isNotEmpty()) {
                BottomRow(note, badges, fg)
            }
        }
    }
}

@Composable
private fun CardLineText(line: CardLine, fg: Color) {
    val indent = (line.indent.toInt() * 12).dp
    val body = MaterialTheme.typography.bodyMedium
    when (line.kind) {
        LineKind.HEADING -> Text(
            line.text,
            style = MaterialTheme.typography.titleSmall,
            maxLines = 2,
            overflow = TextOverflow.Ellipsis,
        )
        LineKind.CHECKBOX_OFF, LineKind.CHECKBOX_ON -> {
            val on = line.kind == LineKind.CHECKBOX_ON
            Row(Modifier.padding(start = indent), verticalAlignment = Alignment.CenterVertically) {
                Icon(
                    painterResource(if (on) R.drawable.ic_check_box else R.drawable.ic_check_box_outline_blank),
                    contentDescription = if (on) "済み" else "未完了",
                    tint = fg.copy(alpha = 0.7f),
                    modifier = Modifier.size(16.dp),
                )
                Spacer(Modifier.width(6.dp))
                Text(
                    line.text,
                    style = body,
                    maxLines = 2,
                    overflow = TextOverflow.Ellipsis,
                    textDecoration = if (on) TextDecoration.LineThrough else null,
                    color = if (on) fg.copy(alpha = 0.6f) else fg,
                )
            }
        }
        LineKind.BULLET -> Text(
            "•  ${line.text}",
            style = body,
            maxLines = 2,
            overflow = TextOverflow.Ellipsis,
            modifier = Modifier.padding(start = indent),
        )
        LineKind.CODE -> Text(
            line.text,
            style = body.copy(fontFamily = FontFamily.Monospace, fontSize = 12.sp),
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
        )
        LineKind.TEXT -> Text(
            line.text,
            style = body,
            maxLines = 3,
            overflow = TextOverflow.Ellipsis,
            modifier = Modifier.padding(start = indent),
        )
    }
}

/** 添付の数と、貼ってある端末のバッジ */
@Composable
private fun BottomRow(note: NoteSummary, badges: Map<String, DeviceBadge>, fg: Color) {
    Row(
        Modifier.fillMaxWidth().padding(top = 4.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        if (note.attachmentCount > 0u) {
            Row(
                Modifier
                    .clip(RoundedCornerShape(8.dp))
                    .background(fg.copy(alpha = 0.08f))
                    .padding(horizontal = 6.dp, vertical = 2.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Icon(
                    painterResource(R.drawable.ic_attach_file),
                    contentDescription = "添付",
                    modifier = Modifier.size(14.dp),
                )
                Text("${note.attachmentCount}", style = MaterialTheme.typography.labelSmall)
            }
        }
        Spacer(Modifier.weight(1f))
        Row(horizontalArrangement = Arrangement.spacedBy((-4).dp)) {
            note.deviceKeys.take(MAX_BADGES).forEach { key ->
                val b = badges[key]
                DeviceDot(b?.name ?: "?", b?.color ?: DeviceColors.unknown)
            }
            val rest = note.deviceKeys.size - MAX_BADGES
            if (rest > 0) {
                Box(
                    Modifier.size(20.dp).clip(CircleShape).background(fg.copy(alpha = 0.15f)),
                    contentAlignment = Alignment.Center,
                ) {
                    Text("+$rest", fontSize = 9.sp, fontWeight = FontWeight.Bold)
                }
            }
        }
    }
}

/** 端末の頭文字の丸（端末ごとの色） */
@Composable
fun DeviceDot(name: String, color: Color, size: Int = 20) {
    Box(
        Modifier.size(size.dp).clip(CircleShape).background(color),
        contentAlignment = Alignment.Center,
    ) {
        Text(
            deviceInitial(name),
            color = Color.White,
            fontSize = (size * 0.5f).sp,
            fontWeight = FontWeight.Bold,
        )
    }
}
