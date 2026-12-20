package com.gskraft.fusen.ui.settings

import androidx.lifecycle.ViewModel
import androidx.lifecycle.ViewModelProvider
import androidx.lifecycle.ViewModelProvider.AndroidViewModelFactory.Companion.APPLICATION_KEY
import androidx.lifecycle.viewModelScope
import androidx.lifecycle.viewmodel.initializer
import androidx.lifecycle.viewmodel.viewModelFactory
import com.gskraft.fusen.FusenApplication
import com.gskraft.fusen.data.FusenRepository
import com.gskraft.fusen.data.SettingsStore
import com.gskraft.fusen.data.ThemeMode
import com.gskraft.fusen.ffi.SyncStatusInfo
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.onStart
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch

data class SettingsUiState(
    val noteCount: UInt? = null,
    val serverUrl: String = "",
    /** 保存済みのトークン（先頭だけ） */
    val savedToken: String = "",
    val checking: Boolean = false,
    val checkResult: String? = null,
    val deviceName: String = "",
    val maxAttachmentMb: Int = 500,
    val prefetchWifiOnly: Boolean = true,
    val grid: Boolean = true,
)

/** 設定（docs/android-spec.md 7.8） */
class SettingsViewModel(
    private val repo: FusenRepository,
    private val settings: SettingsStore,
) : ViewModel() {
    private val _ui = MutableStateFlow(
        SettingsUiState(
            serverUrl = settings.serverUrl,
            savedToken = settings.maskedToken(),
            deviceName = settings.deviceName,
            maxAttachmentMb = settings.maxAttachmentMb,
            prefetchWifiOnly = settings.prefetchWifiOnly,
            grid = settings.gridLayout,
        ),
    )
    val ui: StateFlow<SettingsUiState> = _ui.asStateFlow()
    val status: StateFlow<SyncStatusInfo> = repo.status
    val theme: StateFlow<ThemeMode> = settings.theme

    init {
        viewModelScope.launch {
            repo.changes.onStart { emit(Unit) }.collect {
                runCatching { repo.noteCount() }.onSuccess { n -> _ui.update { it.copy(noteCount = n) } }
            }
        }
    }

    fun save(url: String, token: String) {
        repo.applySettings(url, token)
        _ui.update { it.copy(serverUrl = settings.serverUrl, savedToken = settings.maskedToken()) }
    }

    fun check(url: String, token: String) {
        _ui.update { it.copy(checking = true, checkResult = null) }
        viewModelScope.launch {
            val r = repo.check(url, token)
            _ui.update {
                it.copy(
                    checking = false,
                    checkResult = r.fold(
                        { n -> "接続できました（サーバーの端末 $n 台）" },
                        { e -> "接続できません: ${e.message}" },
                    ),
                )
            }
        }
    }

    fun syncNow() = repo.syncNow()

    fun setTheme(mode: ThemeMode) = settings.setTheme(mode)

    fun setDeviceName(name: String) {
        settings.deviceName = name
        _ui.update { it.copy(deviceName = name) }
    }

    /** 添付の上限（MB）。1 以上の数のときだけ保存する */
    fun setMaxAttachmentMb(mb: Int) {
        if (mb < 1) return
        settings.maxAttachmentMb = mb
        _ui.update { it.copy(maxAttachmentMb = mb) }
        repo.applyOptions()
    }

    fun setPrefetchWifiOnly(on: Boolean) {
        settings.prefetchWifiOnly = on
        _ui.update { it.copy(prefetchWifiOnly = on) }
        repo.applyOptions()
    }

    fun setGrid(grid: Boolean) {
        settings.gridLayout = grid
        _ui.update { it.copy(grid = grid) }
    }

    /** 一覧のボタンで変えたときも合わせる */
    init {
        viewModelScope.launch { settings.grid.collect { g -> _ui.update { it.copy(grid = g) } } }
    }

    object Factory : ViewModelProvider.Factory by viewModelFactory({
        initializer {
            val app = this[APPLICATION_KEY] as FusenApplication
            SettingsViewModel(app.repository, app.settings)
        }
    })
}
