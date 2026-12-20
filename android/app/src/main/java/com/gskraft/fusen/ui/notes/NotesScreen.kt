package com.gskraft.fusen.ui.notes

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.input.TextFieldLineLimits
import androidx.compose.foundation.text.input.clearText
import androidx.compose.foundation.text.input.rememberTextFieldState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FilterChip
import androidx.compose.material3.FloatingActionButton
import androidx.compose.material3.SmallFloatingActionButton
import androidx.compose.material3.TopAppBar
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.pulltorefresh.PullToRefreshBox
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.gskraft.fusen.R
import com.gskraft.fusen.ffi.DeviceSummary
import com.gskraft.fusen.ffi.SyncStateKind
import com.gskraft.fusen.ffi.SyncStatusInfo
import com.gskraft.fusen.ui.editor.EditorArgs
import com.gskraft.fusen.ui.theme.DeviceColors
import com.gskraft.fusen.ui.theme.LocalDarkTheme
import com.gskraft.fusen.ui.theme.NoteColors

/** 一覧（メイン画面。docs/android-spec.md 7.2） */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun NotesScreen(vm: NotesViewModel, openDrawer: () -> Unit, openEditor: (EditorArgs) -> Unit) {
    val ui by vm.ui.collectAsStateWithLifecycle()
    val status by vm.status.collectAsStateWithLifecycle()
    val devices = ui.overview.devices
    val colors = remember(devices) { DeviceColors.assign(devices.map { it.deviceKey }) }
    val badges = remember(devices, colors) {
        devices.associate { it.deviceKey to DeviceBadge(it.name, colors.getValue(it.deviceKey)) }
    }

    val selecting = ui.selected.isNotEmpty()
    BackHandler(enabled = selecting) { vm.clearSelection() }

    Scaffold(
        floatingActionButton = {
            if (!selecting) {
                Row(horizontalArrangement = Arrangement.spacedBy(12.dp), verticalAlignment = Alignment.CenterVertically) {
                    SmallFloatingActionButton(
                        onClick = { openEditor(EditorArgs(null, initialContent = "- [ ] ")) },
                    ) {
                        Icon(painterResource(R.drawable.ic_check_box), contentDescription = "チェックリストで始める")
                    }
                    FloatingActionButton(onClick = { openEditor(EditorArgs(null)) }) {
                        Icon(painterResource(R.drawable.ic_add), contentDescription = "新しい付箋")
                    }
                }
            }
        },
        topBar = {
            Column(Modifier.statusBarsPadding()) {
                if (selecting) {
                    SelectionBar(ui, vm)
                } else {
                    SearchBar(
                        query = ui.query,
                        onQuery = vm::setQuery,
                        grid = ui.grid,
                        onToggleLayout = vm::toggleLayout,
                        status = status,
                        onSyncNow = vm::syncNow,
                        openDrawer = openDrawer,
                    )
                }
                if (devices.isNotEmpty()) {
                    FilterChips(ui, devices, colors, vm)
                }
            }
        },
    ) { padding ->
        PullToRefreshBox(
            isRefreshing = ui.refreshing,
            onRefresh = vm::refresh,
            modifier = Modifier.fillMaxSize().padding(padding),
        ) {
            val pinned = ui.notes.filter { it.pinned }
            val others = ui.notes.filterNot { it.pinned }
            if (ui.loaded && ui.notes.isEmpty()) {
                EmptyMessage(emptyText(ui, devices, status))
            } else {
                NoteGrid(
                    sections = listOf(
                        NoteSection(if (pinned.isEmpty()) null else "固定", true, pinned),
                        NoteSection(if (pinned.isEmpty()) null else "その他", false, others),
                    ),
                    badges = badges,
                    grid = ui.grid,
                    modifier = Modifier.fillMaxSize(),
                    // 右下の FAB に最後のカードが隠れないよう、下を空ける
                    contentPadding = PaddingValues(start = 12.dp, end = 12.dp, top = 4.dp, bottom = 96.dp),
                    selected = ui.selected,
                    onClick = { n -> if (selecting) vm.toggleSelect(n.id) else openEditor(EditorArgs(n.id)) },
                    onLongClick = { n -> vm.toggleSelect(n.id) },
                )
            }
        }
    }
}

/** 選択モードの上部のバー: 選んだ数・ピン留め・色・ごみ箱 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun SelectionBar(ui: NotesUiState, vm: NotesViewModel) {
    var palette by remember { mutableStateOf(false) }
    val allPinned = ui.notes.filter { it.id in ui.selected }.all { it.pinned }
    TopAppBar(
        title = { Text("${ui.selected.size} 件を選択") },
        navigationIcon = {
            IconButton(onClick = vm::clearSelection) {
                Icon(painterResource(R.drawable.ic_close), contentDescription = "選択をやめる")
            }
        },
        actions = {
            IconButton(onClick = vm::pinSelected) {
                Icon(
                    painterResource(if (allPinned) R.drawable.ic_push_pin_fill1 else R.drawable.ic_push_pin),
                    contentDescription = if (allPinned) "ピン留めを外す" else "ピン留め",
                )
            }
            Box {
                IconButton(onClick = { palette = true }) {
                    Icon(painterResource(R.drawable.ic_palette), contentDescription = "色")
                }
                DropdownMenu(expanded = palette, onDismissRequest = { palette = false }) {
                    NoteColors.keys.forEach { (key, label) ->
                        DropdownMenuItem(
                            text = { Text(label) },
                            leadingIcon = {
                                Box(
                                    Modifier.size(20.dp).clip(CircleShape)
                                        .background(NoteColors.background(key, LocalDarkTheme.current)),
                                )
                            },
                            onClick = {
                                palette = false
                                vm.colorSelected(key)
                            },
                        )
                    }
                }
            }
            IconButton(onClick = vm::trashSelected) {
                Icon(painterResource(R.drawable.ic_delete), contentDescription = "ごみ箱へ")
            }
        },
    )
}

/** Keep のような角丸の検索バー（左にドロワー、右に表示の切り替えと同期の状態） */
@Composable
private fun SearchBar(
    query: String,
    onQuery: (String) -> Unit,
    grid: Boolean,
    onToggleLayout: () -> Unit,
    status: SyncStatusInfo,
    onSyncNow: () -> Unit,
    openDrawer: () -> Unit,
) {
    val state = rememberTextFieldState(query)
    LaunchedEffect(state) {
        snapshotFlow { state.text.toString() }.collect(onQuery)
    }
    Surface(
        shape = RoundedCornerShape(28.dp),
        color = MaterialTheme.colorScheme.surfaceContainerHigh,
        modifier = Modifier.fillMaxWidth().padding(horizontal = 12.dp, vertical = 8.dp).height(52.dp),
    ) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            IconButton(onClick = openDrawer) {
                Icon(painterResource(R.drawable.ic_menu), contentDescription = "メニュー")
            }
            Box(Modifier.weight(1f), contentAlignment = Alignment.CenterStart) {
                if (query.isEmpty()) {
                    Text(
                        "付箋を検索",
                        style = MaterialTheme.typography.bodyLarge,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
                BasicTextField(
                    state = state,
                    lineLimits = TextFieldLineLimits.SingleLine,
                    textStyle = MaterialTheme.typography.bodyLarge.copy(
                        color = MaterialTheme.colorScheme.onSurface,
                    ),
                    cursorBrush = SolidColor(MaterialTheme.colorScheme.primary),
                    keyboardOptions = KeyboardOptions(imeAction = ImeAction.Search),
                    modifier = Modifier.fillMaxWidth(),
                )
            }
            if (query.isNotEmpty()) {
                IconButton(onClick = { state.clearText() }) {
                    Icon(painterResource(R.drawable.ic_close), contentDescription = "検索を消す")
                }
            }
            IconButton(onClick = onToggleLayout) {
                Icon(
                    painterResource(if (grid) R.drawable.ic_view_agenda else R.drawable.ic_grid_view),
                    contentDescription = if (grid) "リスト表示" else "グリッド表示",
                )
            }
            SyncStatusButton(status, onSyncNow)
        }
    }
}

/** 同期の状態のアイコン。押すと詳細と「今すぐ同期」 */
@Composable
private fun SyncStatusButton(status: SyncStatusInfo, onSyncNow: () -> Unit) {
    var open by remember { mutableStateOf(false) }
    val (icon, tint) = when (status.state) {
        SyncStateKind.NOT_CONFIGURED -> R.drawable.ic_cloud_off to MaterialTheme.colorScheme.onSurfaceVariant
        SyncStateKind.CONNECTING -> R.drawable.ic_cloud_sync to MaterialTheme.colorScheme.onSurfaceVariant
        SyncStateKind.CONNECTED -> R.drawable.ic_cloud_done to MaterialTheme.colorScheme.primary
        SyncStateKind.OFFLINE -> R.drawable.ic_sync_problem to MaterialTheme.colorScheme.error
    }
    Box {
        IconButton(onClick = { open = true }) {
            Icon(painterResource(icon), contentDescription = "同期の状態", tint = tint)
        }
        DropdownMenu(expanded = open, onDismissRequest = { open = false }) {
            Text(
                syncStatusLabel(status),
                style = MaterialTheme.typography.bodyMedium,
                modifier = Modifier.padding(horizontal = 16.dp, vertical = 8.dp),
            )
            HorizontalDivider()
            DropdownMenuItem(
                text = { Text("今すぐ同期") },
                leadingIcon = { Icon(painterResource(R.drawable.ic_sync), contentDescription = null) },
                enabled = status.state != SyncStateKind.NOT_CONFIGURED,
                onClick = {
                    onSyncNow()
                    open = false
                },
            )
        }
    }
}

/** 同期の状態の文（一覧のメニュー・設定の画面） */
fun syncStatusLabel(s: SyncStatusInfo): String {
    val state = when (s.state) {
        SyncStateKind.NOT_CONFIGURED -> "同期: 未設定（設定でサーバーを登録）"
        SyncStateKind.CONNECTING -> "同期: 接続中…"
        SyncStateKind.CONNECTED -> "同期: 接続済み"
        SyncStateKind.OFFLINE -> "同期: オフライン（${s.message ?: "理由不明"}）"
    }
    return if (s.pending > 0u) "$state・未送信 ${s.pending} 件" else state
}

/** 端末の絞り込みのチップ（横にスクロール。複数選ぶと OR） */
@Composable
private fun FilterChips(
    ui: NotesUiState,
    devices: List<DeviceSummary>,
    colors: Map<String, Color>,
    vm: NotesViewModel,
) {
    LazyRow(
        contentPadding = PaddingValues(horizontal = 12.dp),
        horizontalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        item(key = "all") {
            FilterChip(selected = !ui.filtering, onClick = vm::clearFilter, label = { Text("すべて") })
        }
        items(devices, key = { it.deviceKey }) { d ->
            FilterChip(
                selected = d.deviceKey in ui.selectedKeys,
                onClick = { vm.toggleDevice(d.deviceKey) },
                leadingIcon = {
                    Box(Modifier.size(10.dp).clip(CircleShape).background(colors.getValue(d.deviceKey)))
                },
                label = { Text(deviceChipLabel(d)) },
            )
        }
        item(key = "unplaced") {
            FilterChip(
                selected = ui.unplaced,
                onClick = vm::toggleUnplaced,
                label = { Text("どこにも貼っていない ${ui.overview.unplacedCount}") },
            )
        }
    }
}

/** 「cachyos-main 12」「このAndroid 3」。一度も集合を送っていない端末は「?」を付ける */
private fun deviceChipLabel(d: DeviceSummary): String {
    val name = if (d.isSelf) "このAndroid" else d.name
    val mark = if (d.neverSent) " ?" else ""
    return "$name ${d.placedCount}$mark"
}

/** 空のときの文（状況に合わせる） */
private fun emptyText(ui: NotesUiState, devices: List<DeviceSummary>, status: SyncStatusInfo): String {
    ui.error?.let { return "読み込めません: $it" }
    if (ui.query.isNotBlank()) return "「${ui.query}」に一致する付箋はありません"
    if (ui.filtering) {
        val names = devices.filter { it.deviceKey in ui.selectedKeys }
            .map { if (it.isSelf) "このAndroid" else it.name }
        return when {
            names.isEmpty() -> "どこにも貼っていない付箋はありません"
            names.size == 1 && !ui.unplaced -> "${names[0]} に貼ってある付箋はありません"
            else -> "選んだ端末に貼ってある付箋はありません"
        }
    }
    return if (status.state == SyncStateKind.NOT_CONFIGURED) {
        "付箋はまだありません\nメニューの「設定」でサーバーを登録すると、ほかの端末の付箋が届きます"
    } else {
        "付箋はまだありません"
    }
}

@Composable
private fun EmptyMessage(text: String) {
    // 下に引っ張って同期できるよう、空のときもスクロールできるようにする
    Box(
        Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(horizontal = 32.dp, vertical = 160.dp),
        contentAlignment = Alignment.Center,
    ) {
        Text(
            text,
            style = MaterialTheme.typography.bodyLarge,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
            textAlign = TextAlign.Center,
        )
    }
}
