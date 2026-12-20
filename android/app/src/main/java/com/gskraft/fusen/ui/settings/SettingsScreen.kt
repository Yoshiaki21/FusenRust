package com.gskraft.fusen.ui.settings

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.input.clearText
import androidx.compose.foundation.text.input.rememberTextFieldState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.Card
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedSecureTextField
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Scaffold
import androidx.compose.material3.SegmentedButton
import androidx.compose.material3.SegmentedButtonDefaults
import androidx.compose.material3.SingleChoiceSegmentedButtonRow
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TopAppBar
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.gskraft.fusen.R
import com.gskraft.fusen.data.ThemeMode
import com.gskraft.fusen.ui.history.formatDateTime
import com.gskraft.fusen.ui.notes.syncStatusLabel

/** 設定: 同期の状態・接続先（URL・トークン）・この端末・表示（docs/android-spec.md 7.8） */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun SettingsScreen(vm: SettingsViewModel, openDrawer: () -> Unit) {
    val ui by vm.ui.collectAsStateWithLifecycle()
    val status by vm.status.collectAsStateWithLifecycle()
    val theme by vm.theme.collectAsStateWithLifecycle()
    val context = LocalContext.current
    var url by rememberSaveable { mutableStateOf(ui.serverUrl) }
    var name by rememberSaveable { mutableStateOf(ui.deviceName) }
    var maxMb by rememberSaveable { mutableStateOf(ui.maxAttachmentMb.toString()) }
    val token = rememberTextFieldState()

    Scaffold(
        topBar = {
            TopAppBar(
                title = { Text("設定") },
                navigationIcon = {
                    IconButton(onClick = openDrawer) {
                        Icon(painterResource(R.drawable.ic_menu), contentDescription = "メニュー")
                    }
                },
            )
        },
    ) { padding ->
        Column(
            Modifier
                .fillMaxSize()
                .padding(padding)
                .verticalScroll(rememberScrollState())
                .padding(16.dp),
            verticalArrangement = Arrangement.spacedBy(16.dp),
        ) {
            Card(Modifier.fillMaxWidth()) {
                Column(Modifier.padding(16.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    Text("同期の状態", style = MaterialTheme.typography.titleMedium)
                    Text(syncStatusLabel(status), style = MaterialTheme.typography.bodyMedium)
                    Text(
                        "この端末の付箋 ${ui.noteCount?.toString() ?: "…"} 枚",
                        style = MaterialTheme.typography.bodyMedium,
                    )
                    val detail = MaterialTheme.typography.bodySmall
                    val muted = MaterialTheme.colorScheme.onSurfaceVariant
                    Text(
                        "最後の同期: " + (status.lastSyncedMs?.let { formatDateTime(context, it) } ?: "まだありません"),
                        style = detail,
                        color = muted,
                    )
                    Text("未送信の版: ${status.pending} 件", style = detail, color = muted)
                    status.lastError?.let { Text("最後のエラー: $it", style = detail, color = muted) }
                    OutlinedButton(onClick = vm::syncNow) { Text("今すぐ同期") }
                }
            }
            Card(Modifier.fillMaxWidth()) {
                Column(Modifier.padding(16.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    Text("サーバー", style = MaterialTheme.typography.titleMedium)
                    OutlinedTextField(
                        value = url,
                        onValueChange = { url = it },
                        label = { Text("サーバー URL") },
                        placeholder = { Text("https://fusen.example.com") },
                        singleLine = true,
                        keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Uri),
                        modifier = Modifier.fillMaxWidth(),
                    )
                    OutlinedSecureTextField(
                        state = token,
                        label = { Text("トークン") },
                        placeholder = {
                            Text(if (ui.savedToken.isEmpty()) "fsn_…" else "保存済み（${ui.savedToken}）")
                        },
                        modifier = Modifier.fillMaxWidth(),
                    )
                    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        Button(onClick = {
                            vm.save(url, token.text.toString())
                            token.clearText()
                        }) { Text("保存") }
                        OutlinedButton(
                            onClick = { vm.check(url, token.text.toString()) },
                            enabled = !ui.checking,
                        ) { Text(if (ui.checking) "確認しています…" else "接続を確認") }
                    }
                    ui.checkResult?.let { Text(it, style = MaterialTheme.typography.bodySmall) }
                }
            }
            Card(Modifier.fillMaxWidth()) {
                Column(Modifier.padding(16.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    Text("この端末", style = MaterialTheme.typography.titleMedium)
                    OutlinedTextField(
                        value = name,
                        onValueChange = {
                            name = it
                            vm.setDeviceName(it)
                        },
                        label = { Text("端末名（表示用）") },
                        supportingText = { Text("サーバーでの名前は、トークンを発行したときの名前です") },
                        singleLine = true,
                        modifier = Modifier.fillMaxWidth(),
                    )
                    OutlinedTextField(
                        value = maxMb,
                        onValueChange = { v ->
                            maxMb = v.filter(Char::isDigit).take(6)
                            maxMb.toIntOrNull()?.let(vm::setMaxAttachmentMb)
                        },
                        label = { Text("添付 1 ファイルの上限（MB）") },
                        isError = (maxMb.toIntOrNull() ?: 0) < 1,
                        singleLine = true,
                        keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number),
                        modifier = Modifier.fillMaxWidth(),
                    )
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        Column(Modifier.weight(1f)) {
                            Text("画像の先読みは Wi-Fi のときだけ", style = MaterialTheme.typography.bodyLarge)
                            Text(
                                "オフにすると、モバイル回線でもピン留めした付箋の画像を先に取得します",
                                style = MaterialTheme.typography.bodySmall,
                                color = MaterialTheme.colorScheme.onSurfaceVariant,
                            )
                        }
                        Switch(checked = ui.prefetchWifiOnly, onCheckedChange = vm::setPrefetchWifiOnly)
                    }
                }
            }
            Card(Modifier.fillMaxWidth()) {
                Column(Modifier.padding(16.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    Text("表示", style = MaterialTheme.typography.titleMedium)
                    Text("テーマ", style = MaterialTheme.typography.bodyMedium)
                    SingleChoiceSegmentedButtonRow(Modifier.fillMaxWidth()) {
                        ThemeMode.entries.forEachIndexed { i, mode ->
                            SegmentedButton(
                                selected = theme == mode,
                                onClick = { vm.setTheme(mode) },
                                shape = SegmentedButtonDefaults.itemShape(i, ThemeMode.entries.size),
                            ) { Text(mode.label) }
                        }
                    }
                    Text("一覧の表示", style = MaterialTheme.typography.bodyMedium)
                    SingleChoiceSegmentedButtonRow(Modifier.fillMaxWidth()) {
                        listOf(true to "グリッド", false to "リスト").forEachIndexed { i, (grid, label) ->
                            SegmentedButton(
                                selected = ui.grid == grid,
                                onClick = { vm.setGrid(grid) },
                                shape = SegmentedButtonDefaults.itemShape(i, 2),
                            ) { Text(label) }
                        }
                    }
                }
            }
        }
    }
}
