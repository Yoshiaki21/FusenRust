package com.gskraft.fusen.ui.trash

import android.widget.Toast
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TopAppBar
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.painterResource
import androidx.lifecycle.ViewModel
import androidx.lifecycle.ViewModelProvider
import androidx.lifecycle.ViewModelProvider.AndroidViewModelFactory.Companion.APPLICATION_KEY
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.viewModelScope
import androidx.lifecycle.viewmodel.initializer
import androidx.lifecycle.viewmodel.viewModelFactory
import com.gskraft.fusen.FusenApplication
import com.gskraft.fusen.R
import com.gskraft.fusen.data.FusenRepository
import com.gskraft.fusen.ffi.NoteDetail
import com.gskraft.fusen.ffi.NoteSummary
import com.gskraft.fusen.ffi.PurgeResult
import com.gskraft.fusen.ui.history.NotePreview
import com.gskraft.fusen.ui.history.formatDateTime
import com.gskraft.fusen.ui.notes.NoteGrid
import com.gskraft.fusen.ui.notes.NoteSection
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharedFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.onStart
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch

/** ごみ箱（docs/android-spec.md 7.6）。見る・復元・完全に削除・ごみ箱を空にする */
class TrashViewModel(private val repo: FusenRepository) : ViewModel() {
    private val _notes = MutableStateFlow<List<NoteSummary>?>(null)
    val notes: StateFlow<List<NoteSummary>?> = _notes

    /** 長押しで選んだ付箋 */
    private val _selected = MutableStateFlow<Set<String>>(emptySet())
    val selected: StateFlow<Set<String>> = _selected

    private val _messages = MutableSharedFlow<String>(extraBufferCapacity = 4)
    /** 画面の下に一時的に出す知らせ */
    val messages: SharedFlow<String> = _messages

    init {
        viewModelScope.launch {
            repo.changes.onStart { emit(Unit) }.collect {
                runCatching { repo.listTrash() }.onSuccess { list ->
                    _notes.value = list
                    val ids = list.map { it.id }.toSet()
                    _selected.update { it intersect ids }
                }
            }
        }
    }

    fun toggle(id: String) = _selected.update { if (id in it) it - id else it + id }

    fun clearSelection() {
        _selected.value = emptySet()
    }

    suspend fun detail(id: String): NoteDetail? = runCatching { repo.getNote(id) }.getOrNull()

    fun restore(ids: Collection<String>) {
        viewModelScope.launch {
            ids.forEach { id -> runCatching { repo.restore(id) } }
            _messages.tryEmit("${ids.size} 枚を復元しました")
            clearSelection()
        }
    }

    fun purge(ids: Collection<String>) = run { repo.purge(ids.toList()) }

    fun emptyTrash() = run { repo.emptyTrash() }

    private fun run(f: suspend () -> PurgeResult) {
        viewModelScope.launch {
            runCatching { f() }
                .onSuccess { r ->
                    val msg = buildString {
                        append("${r.purged} 枚を完全に削除しました")
                        if (r.skippedUnsent > 0u) {
                            append("。未送信の版がある ${r.skippedUnsent} 枚は残しました（同期してからもう一度）")
                        }
                    }
                    _messages.tryEmit(msg)
                }
                .onFailure { _messages.tryEmit("削除できません: ${it.message}") }
            clearSelection()
        }
    }

    object Factory : ViewModelProvider.Factory by viewModelFactory({
        initializer {
            TrashViewModel((this[APPLICATION_KEY] as FusenApplication).repository)
        }
    })
}

/** 完全削除の確認（Android のトークンも票に数える。D-014） */
private const val PURGE_NOTE =
    "この端末から履歴・添付ごと削除します。元に戻せません。\n" +
        "他の端末ではごみ箱に残ります。この Android を含むすべての端末で完全に削除すると、サーバーからも削除されます。"

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun TrashScreen(vm: TrashViewModel, openDrawer: () -> Unit) {
    val notes by vm.notes.collectAsStateWithLifecycle()
    val selected by vm.selected.collectAsStateWithLifecycle()
    val context = LocalContext.current
    var viewing by remember { mutableStateOf<String?>(null) }
    /** 確認中の完全削除（null なら出さない。空ならごみ箱を空にする） */
    var confirmPurge by remember { mutableStateOf<Set<String>?>(null) }
    LaunchedEffect(Unit) {
        vm.messages.collect { Toast.makeText(context, it, Toast.LENGTH_LONG).show() }
    }
    BackHandler(enabled = selected.isNotEmpty()) { vm.clearSelection() }

    Scaffold(
        topBar = {
            if (selected.isEmpty()) {
                TopAppBar(
                    title = { Text("ごみ箱") },
                    navigationIcon = {
                        IconButton(onClick = openDrawer) {
                            Icon(painterResource(R.drawable.ic_menu), contentDescription = "メニュー")
                        }
                    },
                    actions = {
                        if (!notes.isNullOrEmpty()) {
                            TextButton(onClick = { confirmPurge = emptySet() }) { Text("ごみ箱を空にする") }
                        }
                    },
                )
            } else {
                TopAppBar(
                    title = { Text("${selected.size} 枚を選択") },
                    navigationIcon = {
                        IconButton(onClick = vm::clearSelection) {
                            Icon(painterResource(R.drawable.ic_close), contentDescription = "選択をやめる")
                        }
                    },
                    actions = {
                        IconButton(onClick = { vm.restore(selected) }) {
                            Icon(painterResource(R.drawable.ic_restore_from_trash), contentDescription = "復元")
                        }
                        IconButton(onClick = { confirmPurge = selected }) {
                            Icon(painterResource(R.drawable.ic_delete_forever), contentDescription = "完全に削除")
                        }
                    },
                )
            }
        },
    ) { padding ->
        val list = notes
        when {
            list == null -> Unit
            list.isEmpty() -> Box(Modifier.fillMaxSize().padding(padding), contentAlignment = Alignment.Center) {
                Text(
                    "ごみ箱は空です",
                    style = MaterialTheme.typography.bodyLarge,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
            else -> NoteGrid(
                sections = listOf(NoteSection(null, false, list)),
                badges = emptyMap(),
                grid = true,
                modifier = Modifier.fillMaxSize().padding(padding),
                selected = selected,
                onClick = { n -> if (selected.isEmpty()) viewing = n.id else vm.toggle(n.id) },
                onLongClick = { n -> vm.toggle(n.id) },
            )
        }
    }

    viewing?.let { id ->
        val detail by produceState<NoteDetail?>(null, id) { value = vm.detail(id) }
        detail?.let { n ->
            NotePreview(
                header = "ごみ箱・${formatDateTime(context, n.updatedAtMs)}",
                title = n.title,
                content = n.content,
                color = n.color,
                onBack = { viewing = null },
            ) { fg ->
                IconButton(onClick = {
                    vm.restore(listOf(id))
                    viewing = null
                }) {
                    Icon(painterResource(R.drawable.ic_restore_from_trash), contentDescription = "復元", tint = fg)
                }
                IconButton(onClick = { confirmPurge = setOf(id) }) {
                    Icon(painterResource(R.drawable.ic_delete_forever), contentDescription = "完全に削除", tint = fg)
                }
            }
        }
    }

    confirmPurge?.let { ids ->
        val all = ids.isEmpty()
        AlertDialog(
            onDismissRequest = { confirmPurge = null },
            title = {
                Text(
                    when {
                        all -> "ごみ箱の ${notes?.size ?: 0} 枚を完全に削除しますか？"
                        ids.size == 1 -> "付箋を完全に削除しますか？"
                        else -> "${ids.size} 枚を完全に削除しますか？"
                    },
                )
            },
            text = { Text(PURGE_NOTE) },
            confirmButton = {
                TextButton(onClick = {
                    confirmPurge = null
                    viewing = null
                    if (all) vm.emptyTrash() else vm.purge(ids)
                }) { Text("完全に削除", color = MaterialTheme.colorScheme.error) }
            },
            dismissButton = { TextButton(onClick = { confirmPurge = null }) { Text("キャンセル") } },
        )
    }
}
