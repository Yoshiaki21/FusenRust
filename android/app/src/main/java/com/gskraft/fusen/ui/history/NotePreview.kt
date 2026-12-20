package com.gskraft.fusen.ui.history

import android.content.Context
import android.text.format.DateUtils
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.produceState
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.gskraft.fusen.R
import com.gskraft.fusen.ffi.MdBlock
import com.gskraft.fusen.ffi.renderMarkdown
import com.gskraft.fusen.ui.editor.MarkdownView
import com.gskraft.fusen.ui.editor.rememberAttachmentOpener
import com.gskraft.fusen.ui.theme.LocalDarkTheme
import com.gskraft.fusen.ui.theme.NoteColors
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

/**
 * 付箋を見るだけの画面（ごみ箱の付箋・履歴の版）。編集はできない。
 * [actions] は右上に並べるボタン（付箋の文字色を受け取る）
 */
@Composable
fun NotePreview(
    header: String,
    title: String,
    content: String,
    color: String,
    onBack: () -> Unit,
    actions: @Composable RowScope.(fg: Color) -> Unit = {},
) {
    val dark = LocalDarkTheme.current
    val bg = NoteColors.background(color, dark)
    val fg = NoteColors.content(dark)
    val blocks by produceState<List<MdBlock>>(emptyList(), content) {
        value = withContext(Dispatchers.IO) { renderMarkdown(content) }
    }
    val opener = rememberAttachmentOpener()
    BackHandler(onBack = onBack)
    Surface(color = bg, contentColor = fg, modifier = Modifier.fillMaxSize()) {
        Column(Modifier.fillMaxSize().statusBarsPadding().navigationBarsPadding()) {
            Row(Modifier.fillMaxWidth().padding(4.dp), verticalAlignment = Alignment.CenterVertically) {
                IconButton(onClick = onBack) {
                    Icon(painterResource(R.drawable.ic_arrow_back), contentDescription = "戻る")
                }
                Text(
                    header,
                    style = MaterialTheme.typography.titleSmall,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                    modifier = Modifier.weight(1f),
                )
                actions(fg)
            }
            Column(
                Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(horizontal = 20.dp),
            ) {
                if (title.isNotBlank()) {
                    Text(
                        title,
                        style = MaterialTheme.typography.titleLarge.copy(fontWeight = FontWeight.Bold),
                        modifier = Modifier.padding(vertical = 8.dp),
                    )
                }
                MarkdownView(
                    blocks,
                    fg,
                    onToggleTask = { _, _, _ -> },
                    modifier = Modifier.padding(bottom = 24.dp),
                    onImageClick = opener::openUrl,
                    onImageLongClick = opener::showActionsForUrl,
                )
            }
        }
    }
}

/** 「12月20日 14:50」（今年なら年を省く） */
fun formatDateTime(context: Context, ms: Long): String =
    DateUtils.formatDateTime(context, ms, DateUtils.FORMAT_SHOW_DATE or DateUtils.FORMAT_SHOW_TIME)
