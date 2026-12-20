package com.gskraft.fusen.ui.notes

import androidx.lifecycle.ViewModel
import androidx.lifecycle.ViewModelProvider
import androidx.lifecycle.ViewModelProvider.AndroidViewModelFactory.Companion.APPLICATION_KEY
import androidx.lifecycle.viewModelScope
import androidx.lifecycle.viewmodel.initializer
import androidx.lifecycle.viewmodel.viewModelFactory
import com.gskraft.fusen.FusenApplication
import com.gskraft.fusen.data.FusenRepository
import com.gskraft.fusen.data.SettingsStore
import com.gskraft.fusen.ffi.DeviceOverview
import com.gskraft.fusen.ffi.NoteFilter
import com.gskraft.fusen.ffi.NoteSummary
import com.gskraft.fusen.ffi.SyncStatusInfo
import kotlinx.coroutines.FlowPreview
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.collectLatest
import kotlinx.coroutines.flow.debounce
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.merge
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import kotlinx.coroutines.withTimeoutOrNull

data class NotesUiState(
    val notes: List<NoteSummary> = emptyList(),
    val overview: DeviceOverview = DeviceOverview(emptyList(), 0u),
    val query: String = "",
    /** 絞り込みで選んでいる端末キー（空で unplaced も false なら「すべて」） */
    val selectedKeys: Set<String> = emptySet(),
    val unplaced: Boolean = false,
    val grid: Boolean = true,
    /** 一度でも読み込んだか（読み込み前に「付箋がありません」を出さない） */
    val loaded: Boolean = false,
    val refreshing: Boolean = false,
    val error: String? = null,
    /** 長押しで選んだ付箋（空なら選択モードではない） */
    val selected: Set<String> = emptySet(),
) {
    val filtering: Boolean get() = selectedKeys.isNotEmpty() || unplaced
}

/** 一覧（docs/android-spec.md 7.2）。付箋・端末の変更の合図で読み直す */
@OptIn(FlowPreview::class)
class NotesViewModel(
    private val repo: FusenRepository,
    private val settings: SettingsStore,
) : ViewModel() {
    private val _ui = MutableStateFlow(
        NotesUiState(
            selectedKeys = settings.filterDeviceKeys,
            unplaced = settings.filterUnplaced,
            grid = settings.gridLayout,
        ),
    )
    val ui: StateFlow<NotesUiState> = _ui.asStateFlow()
    val status: StateFlow<SyncStatusInfo> = repo.status

    /** 検索語・絞り込みが変わった（検索語の入力中は少し待ってから読む） */
    private val reloadRequests = MutableSharedFlow<Unit>(replay = 1, extraBufferCapacity = 1)

    init {
        reloadRequests.tryEmit(Unit)
        viewModelScope.launch {
            merge(reloadRequests.debounce(150), repo.changes).collectLatest { load() }
        }
        viewModelScope.launch {
            settings.grid.collect { g -> _ui.update { it.copy(grid = g) } }
        }
    }

    private suspend fun load() {
        val s = _ui.value
        runCatching {
            val overview = repo.deviceOverview()
            // なくなった端末（トークンを revoke した端末など）は選択から外す。端末を一度も取得していなければ残す
            val known = overview.devices.map { it.deviceKey }.toSet()
            val keys = if (known.isEmpty()) s.selectedKeys else s.selectedKeys intersect known
            if (keys != s.selectedKeys) setFilter(keys, s.unplaced)
            overview to repo.listNotes(s.query, NoteFilter(keys.toList(), s.unplaced))
        }.onSuccess { (overview, notes) ->
            val ids = notes.map { it.id }.toSet()
            _ui.update {
                it.copy(
                    notes = notes,
                    overview = overview,
                    loaded = true,
                    error = null,
                    selected = it.selected intersect ids,
                )
            }
        }.onFailure { e ->
            _ui.update { it.copy(loaded = true, error = e.message) }
        }
    }

    fun setQuery(q: String) {
        _ui.update { it.copy(query = q) }
        reloadRequests.tryEmit(Unit)
    }

    /** 端末のチップを押した（複数選べる。OR） */
    fun toggleDevice(key: String) {
        val s = _ui.value
        setFilter(if (key in s.selectedKeys) s.selectedKeys - key else s.selectedKeys + key, s.unplaced)
    }

    fun toggleUnplaced() {
        val s = _ui.value
        setFilter(s.selectedKeys, !s.unplaced)
    }

    /** 「すべて」: 絞り込みを解除する */
    fun clearFilter() = setFilter(emptySet(), false)

    private fun setFilter(keys: Set<String>, unplaced: Boolean) {
        settings.filterDeviceKeys = keys
        settings.filterUnplaced = unplaced
        _ui.update { it.copy(selectedKeys = keys, unplaced = unplaced) }
        reloadRequests.tryEmit(Unit)
    }

    fun toggleLayout() {
        settings.gridLayout = !_ui.value.grid
    }

    /** 下に引っ張った: 今すぐ同期し、結果が届くか少し経ったら印を消す */
    fun refresh() {
        if (_ui.value.refreshing) return
        _ui.update { it.copy(refreshing = true) }
        viewModelScope.launch {
            repo.syncNow()
            withTimeoutOrNull(REFRESH_TIMEOUT_MS) { repo.changes.first() }
            delay(REFRESH_MIN_MS)
            _ui.update { it.copy(refreshing = false) }
        }
    }

    fun syncNow() = repo.syncNow()

    /** 長押し・選択モード中のタップ: 選択を切り替える */
    fun toggleSelect(id: String) = _ui.update {
        it.copy(selected = if (id in it.selected) it.selected - id else it.selected + id)
    }

    fun clearSelection() = _ui.update { it.copy(selected = emptySet()) }

    /** 選んだ付箋をピン留めする（全部ピン留め済みなら外す） */
    fun pinSelected() = onSelected { ids, notes ->
        val pin = !notes.filter { it.id in ids }.all { it.pinned }
        ids.forEach { repo.setPinned(it, pin) }
    }

    fun colorSelected(color: String) = onSelected { ids, _ -> ids.forEach { repo.setColor(it, color) } }

    fun trashSelected() = onSelected { ids, _ -> ids.forEach { repo.trash(it) } }

    private fun onSelected(f: suspend (Set<String>, List<NoteSummary>) -> Unit) {
        val s = _ui.value
        if (s.selected.isEmpty()) return
        _ui.update { it.copy(selected = emptySet()) }
        viewModelScope.launch {
            runCatching { f(s.selected, s.notes) }
                .onFailure { e -> _ui.update { it.copy(error = e.message) } }
        }
    }

    private companion object {
        const val REFRESH_TIMEOUT_MS = 3_000L
        const val REFRESH_MIN_MS = 300L
    }

    object Factory : ViewModelProvider.Factory by viewModelFactory({
        initializer {
            val app = this[APPLICATION_KEY] as FusenApplication
            NotesViewModel(app.repository, app.settings)
        }
    })
}
