package com.gskraft.fusen.ui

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
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedSecureTextField
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.material3.TopAppBar
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.gskraft.fusen.ffi.SyncStateKind
import com.gskraft.fusen.ffi.SyncStatusInfo

/** Phase B の画面: 付箋の数・同期の状態・接続先の設定（一覧は Phase C で作る） */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun MainScreen(vm: MainViewModel) {
    val ui by vm.ui.collectAsStateWithLifecycle()
    val status by vm.status.collectAsStateWithLifecycle()
    var url by rememberSaveable { mutableStateOf(ui.serverUrl) }
    val token = rememberTextFieldState()

    Scaffold(topBar = { TopAppBar(title = { Text("FusenRust") }) }) { padding ->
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
                    Text(
                        "付箋 ${ui.noteCount?.toString() ?: "…"} 枚",
                        style = MaterialTheme.typography.headlineMedium,
                    )
                    Text(statusLabel(status), style = MaterialTheme.typography.bodyMedium)
                    ui.error?.let { Text(it, color = MaterialTheme.colorScheme.error) }
                    OutlinedButton(onClick = vm::syncNow) { Text("今すぐ同期") }
                }
            }
            Card(Modifier.fillMaxWidth()) {
                Column(Modifier.padding(16.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    Text("同期", style = MaterialTheme.typography.titleMedium)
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
        }
    }
}

private fun statusLabel(s: SyncStatusInfo): String {
    val state = when (s.state) {
        SyncStateKind.NOT_CONFIGURED -> "同期: 未設定"
        SyncStateKind.CONNECTING -> "同期: 接続中…"
        SyncStateKind.CONNECTED -> "同期: 接続済み"
        SyncStateKind.OFFLINE -> "同期: オフライン（${s.message ?: ""}）"
    }
    return if (s.pending > 0u) "$state・未送信 ${s.pending} 件" else state
}
