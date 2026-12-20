package com.gskraft.fusen.ui

import android.widget.Toast
import androidx.compose.runtime.remember
import androidx.compose.foundation.background
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.ui.Alignment
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.repeatOnLifecycle
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Row
import androidx.compose.material3.VerticalDivider
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.key
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.DrawerValue
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalDrawerSheet
import androidx.compose.material3.ModalNavigationDrawer
import com.gskraft.fusen.ui.editor.LocalImageLoader
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.material3.NavigationDrawerItem
import androidx.compose.material3.NavigationDrawerItemDefaults
import androidx.compose.material3.Text
import androidx.compose.material3.rememberDrawerState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.listSaver
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.unit.dp
import androidx.lifecycle.viewmodel.compose.viewModel
import androidx.lifecycle.viewmodel.initializer
import androidx.lifecycle.viewmodel.viewModelFactory
import com.gskraft.fusen.FusenApplication
import com.gskraft.fusen.R
import com.gskraft.fusen.ui.editor.EditorArgs
import com.gskraft.fusen.ui.editor.EditorScreen
import com.gskraft.fusen.ui.editor.EditorViewModel
import com.gskraft.fusen.ui.notes.NotesScreen
import com.gskraft.fusen.ui.notes.NotesViewModel
import com.gskraft.fusen.ui.settings.SettingsScreen
import com.gskraft.fusen.ui.settings.SettingsViewModel
import com.gskraft.fusen.ui.trash.TrashScreen
import com.gskraft.fusen.ui.trash.TrashViewModel
import kotlinx.coroutines.launch

/** 一覧と編集画面を左右に並べる画面の幅（Fold の内側・タブレット） */
private val TWO_PANE_MIN_WIDTH = 700.dp

/** ドロワーの行き先（docs/android-spec.md 7.1） */
enum class Destination(val label: String, val icon: Int) {
    Notes("付箋", R.drawable.ic_sticky_note_2),
    Trash("ごみ箱", R.drawable.ic_delete),
    Settings("設定", R.drawable.ic_settings),
}

/** 編集画面を開いている間の情報（`seq` は開くたびに増やし、ViewModel を開くごとに作る） */
data class EditorSession(val seq: Int, val args: EditorArgs) {
    companion object {
        val Saver = listSaver<EditorSession?, Any?>(
            save = { s ->
                if (s == null) {
                    emptyList()
                } else {
                    listOf(s.seq, s.args.noteId, s.args.startEditing, s.args.initialContent, s.args.initialTitle)
                }
            },
            restore = { l ->
                if (l.isEmpty()) {
                    null
                } else {
                    EditorSession(
                        l[0] as Int,
                        EditorArgs(l[1] as String?, l[2] as Boolean, l[3] as String?, l[4] as String?),
                    )
                }
            },
        )
    }
}

/** アプリ全体: ドロワーと画面の切り替え */
@Composable
fun FusenApp(onShareDone: () -> Unit = {}) {
    var dest by rememberSaveable { mutableStateOf(Destination.Notes) }
    val drawer = rememberDrawerState(DrawerValue.Closed)
    val scope = rememberCoroutineScope()
    val openDrawer: () -> Unit = { scope.launch { drawer.open() } }
    // 開いている編集画面（Fold の開閉などで Activity が作り直されても残す）
    var editor by rememberSaveable(stateSaver = EditorSession.Saver) { mutableStateOf<EditorSession?>(null) }
    var seq by rememberSaveable { mutableIntStateOf(0) }
    // 開いている編集画面の ViewModel（左右 2 列で別の付箋を開くとき、前の付箋を保存するため）
    var editorVm by remember { mutableStateOf<EditorViewModel?>(null) }
    val openEditor: (EditorArgs) -> Unit = { args ->
        editorVm?.close()
        seq += 1
        editor = EditorSession(seq, args)
    }

    val app = LocalContext.current.applicationContext as FusenApplication
    val context = LocalContext.current
    val lifecycle = LocalLifecycleOwner.current.lifecycle
    // 共有から作った付箋の編集画面（閉じたら共有したアプリに戻る）
    var shareSeq by rememberSaveable { mutableIntStateOf(-1) }
    var sharing by remember { mutableStateOf(false) }
    // 他のアプリの「共有」で受け取ったものを付箋にして開く（docs/android-spec.md 7.5）。
    // 前面の Activity だけが受け取る（共有したアプリのタスクに別の Activity ができることがあるため）
    LaunchedEffect(Unit) {
        lifecycle.repeatOnLifecycle(Lifecycle.State.STARTED) {
            app.repository.pendingShare.collect { share ->
                if (share == null || !app.repository.pendingShare.compareAndSet(share, null)) return@collect
                sharing = true
                try {
                    val id = app.repository.createFromShare(share)
                    openEditor(EditorArgs(id, startEditing = false))
                    shareSeq = seq
                } catch (e: Exception) {
                    Toast.makeText(context, "付箋にできません: ${e.message}", Toast.LENGTH_LONG).show()
                } finally {
                    sharing = false
                }
            }
        }
    }

    // 起動時に下書きが残っていたら、その付箋を編集状態で開き直す（spec.md 4.2）
    LaunchedEffect(Unit) {
        if (editor != null || app.repository.pendingShare.value != null) return@LaunchedEffect
        app.settings.newNoteDraft?.let { d ->
            val (t, c) = d.split(EditorViewModel.DRAFT_SEPARATOR, limit = 2).let { it[0] to it.getOrElse(1) { "" } }
            openEditor(EditorArgs(null, initialTitle = t, initialContent = c))
            return@LaunchedEffect
        }
        runCatching { app.repository.drafts() }.getOrNull()?.firstOrNull()?.let { d ->
            openEditor(EditorArgs(d.noteId, startEditing = true, initialContent = d.content))
        }
    }

    // 一覧以外では戻るで一覧へ
    BackHandler(enabled = editor == null && dest != Destination.Notes && !drawer.isOpen) { dest = Destination.Notes }

    // 編集画面は一覧の上に重ねる（閉じたとき一覧のスクロール位置が残るように）。
    // 幅の広い画面（Fold の内側・タブレット）では一覧の右に並べる
    // 添付の画像は repository から読む（本文の整形表示・カード）
    CompositionLocalProvider(LocalImageLoader provides app.repository::image) {
        BoxWithConstraints(Modifier.fillMaxSize()) {
            val twoPane = maxWidth >= TWO_PANE_MIN_WIDTH
            val editorPane: @Composable (EditorSession) -> Unit = { session ->
                val vm: EditorViewModel = viewModel(
                    key = "editor:${session.seq}",
                    factory = viewModelFactory {
                        initializer { EditorViewModel(app.repository, app.settings, session.args) }
                    },
                )
                SideEffect { editorVm = vm }
                EditorScreen(vm, onClosed = {
                    if (editor?.seq == session.seq) {
                        editor = null
                        editorVm = null
                    }
                    if (session.seq == shareSeq) {
                        shareSeq = -1
                        onShareDone()
                    }
                })
            }
            Row(Modifier.fillMaxSize()) {
                Box(Modifier.weight(1f)) {
                    ModalNavigationDrawer(
                        drawerState = drawer,
                        drawerContent = {
                            ModalDrawerSheet {
                                Text(
                                    "FusenRust",
                                    style = MaterialTheme.typography.titleLarge,
                                    modifier = Modifier.padding(start = 28.dp, end = 28.dp, top = 20.dp),
                                )
                                Text(
                                    app.settings.deviceName,
                                    style = MaterialTheme.typography.bodyMedium,
                                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                                    modifier = Modifier.padding(start = 28.dp, end = 28.dp, top = 4.dp, bottom = 16.dp),
                                )
                                Destination.entries.forEach { d ->
                                    NavigationDrawerItem(
                                        label = { Text(d.label) },
                                        icon = { Icon(painterResource(d.icon), contentDescription = null) },
                                        selected = d == dest,
                                        onClick = {
                                            dest = d
                                            scope.launch { drawer.close() }
                                        },
                                        modifier = Modifier.padding(NavigationDrawerItemDefaults.ItemPadding),
                                    )
                                }
                            }
                        },
                    ) {
                        when (dest) {
                            Destination.Notes ->
                                NotesScreen(viewModel(factory = NotesViewModel.Factory), openDrawer, openEditor)
                            Destination.Trash -> TrashScreen(viewModel(factory = TrashViewModel.Factory), openDrawer)
                            Destination.Settings ->
                                SettingsScreen(viewModel(factory = SettingsViewModel.Factory), openDrawer)
                        }
                    }
                }
                if (twoPane) {
                    editor?.let { session ->
                        VerticalDivider()
                        Box(Modifier.weight(1f)) { key(session.seq) { editorPane(session) } }
                    }
                }
            }
            if (!twoPane) editor?.let { session -> key(session.seq) { editorPane(session) } }
            if (sharing) {
                Box(
                    Modifier.fillMaxSize().background(MaterialTheme.colorScheme.scrim.copy(alpha = 0.4f)),
                    contentAlignment = Alignment.Center,
                ) { CircularProgressIndicator() }
            }
        }
    }
}
