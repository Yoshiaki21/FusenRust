package com.gskraft.fusen.ui

import androidx.lifecycle.ViewModel
import androidx.lifecycle.ViewModelProvider
import androidx.lifecycle.viewModelScope
import androidx.lifecycle.viewmodel.initializer
import androidx.lifecycle.viewmodel.viewModelFactory
import androidx.lifecycle.ViewModelProvider.AndroidViewModelFactory.Companion.APPLICATION_KEY
import com.gskraft.fusen.FusenApplication
import com.gskraft.fusen.data.FusenRepository
import com.gskraft.fusen.data.SettingsStore
import com.gskraft.fusen.ffi.SyncStatusInfo
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch

data class MainUiState(
    val noteCount: UInt? = null,
    val error: String? = null,
    val serverUrl: String = "",
    /** 保存済みのトークン（先頭だけ） */
    val savedToken: String = "",
    val checking: Boolean = false,
    val checkResult: String? = null,
)

class MainViewModel(
    private val repo: FusenRepository,
    private val settings: SettingsStore,
) : ViewModel() {
    private val _ui = MutableStateFlow(
        MainUiState(serverUrl = settings.serverUrl, savedToken = settings.maskedToken()),
    )
    val ui: StateFlow<MainUiState> = _ui.asStateFlow()
    val status: StateFlow<SyncStatusInfo> = repo.status

    init {
        refresh()
        viewModelScope.launch { repo.changes.collect { refresh() } }
    }

    fun refresh() {
        viewModelScope.launch {
            runCatching { repo.noteCount() }
                .onSuccess { n -> _ui.update { it.copy(noteCount = n, error = null) } }
                .onFailure { e -> _ui.update { it.copy(error = e.message) } }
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

    companion object {
        val Factory: ViewModelProvider.Factory = viewModelFactory {
            initializer {
                val app = this[APPLICATION_KEY] as FusenApplication
                MainViewModel(app.repository, app.settings)
            }
        }
    }
}
