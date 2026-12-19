package com.gskraft.fusen.data

import android.content.Context
import android.util.Log
import com.gskraft.fusen.ffi.FfiException
import com.gskraft.fusen.ffi.FusenCore
import com.gskraft.fusen.ffi.SyncListener
import com.gskraft.fusen.ffi.SyncStateKind
import com.gskraft.fusen.ffi.SyncStatusInfo
import com.gskraft.fusen.ffi.checkConnection
import java.io.File
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharedFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext

/**
 * Rust の FusenCore への窓口。FFI の呼び出しは必ず Dispatchers.IO で行う（docs/android-spec.md 6.1）。
 * データは filesDir/fusen/（fusen.db と blobs/）。
 */
class FusenRepository(context: Context, private val settings: SettingsStore) {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)
    private val dataDir = File(context.filesDir, "fusen").absolutePath
    private val openLock = Mutex()
    private var core: FusenCore? = null

    private val _status = MutableStateFlow(
        SyncStatusInfo(SyncStateKind.NOT_CONFIGURED, null, 0u),
    )
    /** 同期の状態 */
    val status: StateFlow<SyncStatusInfo> = _status

    private val _changes = MutableSharedFlow<Unit>(extraBufferCapacity = 16)
    /** 付箋・端末の集合が変わった（一覧を読み直す合図） */
    val changes: SharedFlow<Unit> = _changes

    private val listener = object : SyncListener {
        override fun onStatus(status: SyncStatusInfo) {
            _status.value = status
            _changes.tryEmit(Unit)
        }

        override fun onNotesChanged(changed: List<String>, newNotes: List<String>) {
            _changes.tryEmit(Unit)
        }

        override fun onDevicesChanged() {
            _changes.tryEmit(Unit)
        }

        override fun onBlobsFetched() {
            _changes.tryEmit(Unit)
        }
    }

    /** FusenCore（初回に開く）。IO スレッドから呼ぶ */
    suspend fun core(): FusenCore = openLock.withLock {
        core ?: withContext(Dispatchers.IO) { FusenCore.open(dataDir) }.also { core = it }
    }

    suspend fun noteCount(): UInt = withContext(Dispatchers.IO) { core().noteCount() }

    /** 前面に来た: 同期を始める（設定が空なら「未設定」になる） */
    fun onForeground() {
        scope.launch {
            runCatching { core().startSync(settings.serverUrl, settings.token, listener) }
                .onFailure { Log.e(TAG, "同期を始められません", it) }
        }
    }

    /** バックグラウンドに回った: WebSocket を切る（常駐しない） */
    fun onBackground() {
        scope.launch { core?.stopSync() }
    }

    /** 設定を保存して接続し直す */
    fun applySettings(url: String, token: String) {
        settings.serverUrl = url
        if (token.isNotBlank()) settings.token = token
        onForeground()
    }

    fun syncNow() {
        scope.launch { core?.syncNow() }
    }

    /** 接続の確認。成功したら端末の数、失敗したら理由 */
    suspend fun check(url: String, token: String): Result<UInt> = withContext(Dispatchers.IO) {
        try {
            Result.success(checkConnection(url, token.ifBlank { settings.token }))
        } catch (e: FfiException) {
            Result.failure(e)
        }
    }

    private companion object {
        const val TAG = "FusenRepository"
    }
}
