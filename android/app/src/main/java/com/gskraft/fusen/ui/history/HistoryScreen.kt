package com.gskraft.fusen.ui.history

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.ListItem
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TopAppBar
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.painterResource
import com.gskraft.fusen.R
import com.gskraft.fusen.data.FusenRepository
import com.gskraft.fusen.ffi.FfiException
import com.gskraft.fusen.ffi.RevisionInfo
import com.gskraft.fusen.ffi.RevisionKindInfo
import kotlinx.coroutines.launch

/** 版の操作の名前（デスクトップの管理画面と同じ） */
fun RevisionKindInfo.label(): String = when (this) {
    RevisionKindInfo.EDIT -> "編集"
    RevisionKindInfo.COLOR -> "色の変更"
    RevisionKindInfo.ATTACH -> "添付の追加"
    RevisionKindInfo.DETACH -> "添付の削除"
    RevisionKindInfo.DELETE -> "ごみ箱へ移動"
    RevisionKindInfo.RESTORE -> "復元"
    RevisionKindInfo.REVERT -> "版を戻す"
    RevisionKindInfo.TITLE -> "タイトルの変更"
    RevisionKindInfo.OTHER -> "その他"
}

/**
 * 付箋の履歴（docs/android-spec.md 7.7）。版を選ぶと整形表示し、「この版に戻す」で revert 版を作る。
 * 戻したら [onReverted] を呼ぶ（編集画面を読み直して履歴を閉じる）
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun HistoryScreen(repo: FusenRepository, noteId: String, onClose: () -> Unit, onReverted: () -> Unit) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    var revisions by remember { mutableStateOf<List<RevisionInfo>?>(null) }
    var error by remember { mutableStateOf<String?>(null) }
    var selected by remember { mutableStateOf<RevisionInfo?>(null) }
    var confirm by remember { mutableStateOf<RevisionInfo?>(null) }
    LaunchedEffect(noteId) {
        try {
            revisions = repo.history(noteId)
        } catch (e: FfiException) {
            error = e.message
        }
    }
    BackHandler(onBack = onClose)

    Scaffold(
        topBar = {
            TopAppBar(
                title = { Text("履歴") },
                navigationIcon = {
                    IconButton(onClick = onClose) {
                        Icon(painterResource(R.drawable.ic_arrow_back), contentDescription = "戻る")
                    }
                },
            )
        },
    ) { padding ->
        val list = revisions
        when {
            error != null -> Box(Modifier.fillMaxSize().padding(padding), contentAlignment = Alignment.Center) {
                Text("履歴を読めません: $error", color = MaterialTheme.colorScheme.error)
            }
            list == null -> Box(Modifier.fillMaxSize().padding(padding), contentAlignment = Alignment.Center) {
                CircularProgressIndicator()
            }
            else -> LazyColumn(Modifier.fillMaxSize().padding(padding)) {
                items(list, key = { it.rev }) { r ->
                    ListItem(
                        headlineContent = {
                            val marks = listOfNotNull(
                                "最新".takeIf { r.isHead },
                                "競合".takeIf { r.conflict },
                                "未送信".takeIf { r.pending },
                            ).joinToString("・")
                            Text(r.kind.label() + if (marks.isEmpty()) "" else "（$marks）")
                        },
                        supportingContent = {
                            Text("${formatDateTime(context, r.editedAtMs)}・${r.deviceLabel}")
                        },
                        leadingContent = {
                            if (r.conflict) {
                                Icon(
                                    painterResource(R.drawable.ic_warning),
                                    contentDescription = "競合",
                                    tint = MaterialTheme.colorScheme.error,
                                )
                            } else {
                                Icon(painterResource(R.drawable.ic_history), contentDescription = null)
                            }
                        },
                        modifier = Modifier.clickable { selected = r },
                    )
                    HorizontalDivider()
                }
            }
        }
    }

    selected?.let { r ->
        NotePreview(
            header = "${formatDateTime(context, r.editedAtMs)}・${r.kind.label()}",
            title = r.title,
            content = r.content,
            color = r.color,
            onBack = { selected = null },
        ) { fg ->
            if (!r.isHead) {
                TextButton(onClick = { confirm = r }) { Text("この版に戻す", color = fg) }
            }
        }
    }
    confirm?.let { r ->
        AlertDialog(
            onDismissRequest = { confirm = null },
            title = { Text("この版に戻しますか？") },
            text = { Text("${formatDateTime(context, r.editedAtMs)} の本文・色・添付で新しい版を作ります。今の版も履歴に残ります。") },
            confirmButton = {
                TextButton(onClick = {
                    confirm = null
                    scope.launch {
                        try {
                            repo.revert(noteId, r.rev)
                            onReverted()
                        } catch (e: FfiException) {
                            error = e.message
                            selected = null
                        }
                    }
                }) { Text("戻す") }
            },
            dismissButton = { TextButton(onClick = { confirm = null }) { Text("キャンセル") } },
        )
    }
}
