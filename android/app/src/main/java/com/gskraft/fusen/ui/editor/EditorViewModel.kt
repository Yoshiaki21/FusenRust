package com.gskraft.fusen.ui.editor

import android.net.Uri
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.foundation.text.input.setTextAndPlaceCursorAtEnd
import androidx.compose.ui.text.TextRange
import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import com.gskraft.fusen.data.FusenRepository
import com.gskraft.fusen.data.SettingsStore
import com.gskraft.fusen.ffi.AttachmentInfo
import com.gskraft.fusen.ffi.DeviceSummary
import com.gskraft.fusen.ffi.MdBlock
import com.gskraft.fusen.ffi.SnippetKind
import com.gskraft.fusen.ffi.insertReference as ffiInsertReference
import com.gskraft.fusen.ffi.insertSnippet
import com.gskraft.fusen.ffi.renderMarkdown
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext

/** 編集画面を開くときの指定 */
data class EditorArgs(
    /** 既存の付箋。null なら新しい付箋（書き終えてから作る） */
    val noteId: String?,
    /** 編集状態で始める（新しい付箋・下書きの復元） */
    val startEditing: Boolean = noteId == null,
    /** 本文の初期値（下書き・「チェックリストで始める」）。null なら付箋の本文 */
    val initialContent: String? = null,
    val initialTitle: String? = null,
)

data class EditorUi(
    val id: String? = null,
    val loaded: Boolean = false,
    /** 本文を編集中か（false なら整形表示） */
    val editing: Boolean = false,
    val color: String = "yellow",
    val pinned: Boolean = false,
    val deviceKeys: List<String> = emptyList(),
    /** 全端末（バッジの名前と色を決める） */
    val devices: List<DeviceSummary> = emptyList(),
    val blocks: List<MdBlock> = emptyList(),
    val updatedAtMs: Long? = null,
    val editedHere: Boolean = false,
    val conflict: Boolean = false,
    /** 編集中に他の端末で更新された（内容は上書きしない。spec.md 4.4） */
    val remoteUpdated: Boolean = false,
    /** 付箋に付いている添付 */
    val attachments: List<AttachmentInfo> = emptyList(),
    /** 添付を取り込み中 */
    val busy: Boolean = false,
    val showHistory: Boolean = false,
    val closed: Boolean = false,
    val error: String? = null,
)

/**
 * 編集画面（docs/android-spec.md 7.3）。
 * 版を作るのは: 閉じたとき・整形表示に戻したとき・アプリが裏に回ったとき（本文が変われば edit、タイトルだけなら title）。
 * 編集中は数秒ごとに下書きを保存する
 */
class EditorViewModel(
    private val repo: FusenRepository,
    private val settings: SettingsStore,
    args: EditorArgs,
) : ViewModel() {
    val title = TextFieldState(args.initialTitle ?: "")
    val content = TextFieldState(args.initialContent ?: "")

    private val _ui = MutableStateFlow(EditorUi(id = args.noteId, editing = args.startEditing))
    val ui: StateFlow<EditorUi> = _ui.asStateFlow()

    /** 編集を始めたときの版の操作 ID（競合の判定に使う。版の番号は同期で仮番号から変わるので番号では覚えない。D-010） */
    private var baseOp: String? = null
    private val saveLock = Mutex()
    private var draftJob: Job? = null
    private var lastDraft: String = content.text.toString()

    /**
     * 入力欄に最後に読み込んだ（か保存した）タイトルと本文。保存のとき、これと同じなら版を作らない。
     * 最新の版と比べると、編集中に他の端末で更新されたとき、何も変えていないのに古い本文で上書きしてしまう
     */
    private var savedTitle: String? = null
    private var savedContent: String? = null

    init {
        viewModelScope.launch {
            if (args.noteId != null) {
                // 最初の読み込み: 指定のない欄（下書きの復元ならタイトル）は付箋の内容にする
                reload(keepTitle = args.initialTitle != null, keepContent = args.initialContent != null)
            } else {
                _ui.update { it.copy(loaded = true) }
            }
            if (_ui.value.editing) startDraftLoop()
        }
        viewModelScope.launch {
            repo.remoteChanged.collect { ids ->
                val id = _ui.value.id ?: return@collect
                if (id !in ids) return@collect
                if (!_ui.value.editing) {
                    reload()
                    return@collect
                }
                // 自分の版の番号が確定しただけのときも知らせが来るので、最新の版が他の端末のものか確かめる
                // （デスクトップの付箋ウィンドウと同じ判定）
                val n = runCatching { repo.getNote(id) }.getOrNull() ?: return@collect
                if (!n.editedHere && n.opId != baseOp) _ui.update { it.copy(remoteUpdated = true) }
            }
        }
    }

    /** 付箋を読み直す。`keepFields` なら入力欄（編集中の文字）は変えない */
    private suspend fun reload(keepFields: Boolean = _ui.value.editing) = reload(keepFields, keepFields)

    private suspend fun reload(keepTitle: Boolean, keepContent: Boolean) {
        val id = _ui.value.id ?: return
        runCatching { repo.getNote(id) }
            .onSuccess { n ->
                if (!keepTitle) {
                    title.setTextAndPlaceCursorAtEnd(n.title)
                    savedTitle = n.title
                }
                if (!keepContent) {
                    content.setTextAndPlaceCursorAtEnd(n.content)
                    lastDraft = n.content
                    savedContent = n.content
                }
                if (baseOp == null || !_ui.value.editing) baseOp = n.opId
                val blocks = withContext(Dispatchers.IO) { renderMarkdown(n.content) }
                val devices = runCatching { repo.deviceOverview().devices }.getOrDefault(emptyList())
                val attachments = runCatching { repo.attachments(id) }.getOrDefault(emptyList())
                _ui.update {
                    it.copy(
                        loaded = true,
                        color = n.color,
                        pinned = n.pinned,
                        deviceKeys = n.deviceKeys,
                        devices = devices,
                        blocks = blocks,
                        attachments = attachments,
                        updatedAtMs = n.updatedAtMs,
                        editedHere = n.editedHere,
                        conflict = n.conflict,
                        error = null,
                    )
                }
            }
            .onFailure { e -> _ui.update { it.copy(loaded = true, error = e.message) } }
    }

    /** 本文をタップした: 編集を始める */
    fun startEditing() {
        if (_ui.value.editing) return
        _ui.update { it.copy(editing = true, remoteUpdated = false) }
        startDraftLoop()
    }

    /** 整形表示に戻す（保存する） */
    fun stopEditing() {
        viewModelScope.launch {
            save()
            draftJob?.cancel()
            _ui.update { it.copy(editing = false, remoteUpdated = false) }
            reload(keepFields = false)
        }
    }

    /** 履歴の画面で使う */
    val repository: FusenRepository get() = repo

    /** 履歴を開く前に、編集中なら保存して整形表示に戻す */
    fun openHistory() {
        viewModelScope.launch {
            if (_ui.value.editing) {
                save()
                draftJob?.cancel()
                _ui.update { it.copy(editing = false, remoteUpdated = false) }
                reload(keepFields = false)
            }
            _ui.update { it.copy(showHistory = true) }
        }
    }

    /** 履歴を閉じる。版を戻したら読み直す */
    fun closeHistory(reverted: Boolean) {
        _ui.update { it.copy(showHistory = false) }
        if (reverted) viewModelScope.launch { reload(keepFields = false) }
    }

    /** 閉じる（保存してから） */
    fun close() {
        draftJob?.cancel()
        viewModelScope.launch {
            save()
            _ui.update { it.copy(closed = true) }
        }
    }

    /** アプリが裏に回った: 版を作る（編集は続ける） */
    fun onBackground() {
        viewModelScope.launch { save() }
    }

    /** 版を作る。変わっていなければ作らない */
    private suspend fun save() = saveLock.withLock {
        val t = title.text.toString()
        val c = content.text.toString()
        val id = _ui.value.id
        runCatching {
            if (id == null) {
                if (t.isBlank() && c.isBlank()) {
                    settings.newNoteDraft = null
                    return@runCatching
                }
                create(t, c)
            } else {
                if (t == savedTitle && c == savedContent) {
                    // 何も変えていない（他の端末の変更を古い本文で上書きしない）
                    repo.clearDraft(id)
                    return@runCatching
                }
                if (repo.saveNote(id, t, c, baseOp)) baseOp = repo.getNote(id).opId
                savedTitle = t
                savedContent = c
                lastDraft = c
            }
        }.onFailure { e -> _ui.update { it.copy(error = "保存できません: ${e.message}") } }
    }

    /** 新しい付箋を今の入力で作る（saveLock の中で呼ぶ） */
    private suspend fun create(t: String, c: String): String {
        val newId = repo.createNote(t, c, _ui.value.color, _ui.value.pinned)
        settings.newNoteDraft = null
        savedTitle = t
        savedContent = c
        _ui.update { it.copy(id = newId) }
        reload(keepFields = true)
        baseOp = repo.getNote(newId).opId
        return newId
    }

    /** 付箋の ID（新しい付箋でまだ作っていなければ、今の入力で作る。添付を付けるため） */
    private suspend fun ensureCreated(): String = saveLock.withLock {
        _ui.value.id ?: create(title.text.toString(), content.text.toString())
    }

    /**
     * 「＋」メニューの写真・カメラ・ファイル（docs/android-spec.md 7.3・7.4）。
     * 編集中ならカーソルの位置に参照を挿入し（保存のときに版に含まれる）、整形表示中なら付箋の末尾に付ける（attach 版）
     */
    fun addAttachment(uri: Uri, fallbackName: String) {
        viewModelScope.launch {
            _ui.update { it.copy(busy = true) }
            attempt {
                val id = ensureCreated()
                val a = repo.importUri(id, uri, fallbackName)
                if (_ui.value.editing) {
                    insertReference(a.reference)
                    _ui.update { it.copy(attachments = it.attachments.filter { x -> x.id != a.id } + a) }
                } else {
                    repo.attachToNote(id, a.id)
                    reload(keepFields = false)
                }
            }
            _ui.update { it.copy(busy = false) }
        }
    }

    /** 添付を付箋から外す（本文の参照も消す）。編集中なら入力欄の参照も消す */
    fun detach(a: AttachmentInfo) {
        val id = _ui.value.id ?: return
        if (_ui.value.editing) {
            val pattern = Regex("!?\\[[^\\]]*\\]\\(attachment://${Regex.escape(a.id)}\\)\\n?")
            val text = content.text.toString()
            val replaced = pattern.replace(text, "")
            if (replaced != text) content.setTextAndPlaceCursorAtEnd(replaced)
        }
        viewModelScope.launch {
            attempt { repo.detachAttachment(id, a.id) }
            reload()
        }
    }

    /** カーソルの位置に参照を入れる。表の行の中なら改行を足さずにセルの中へ（D-031） */
    private fun insertReference(reference: String) {
        val text = content.text.toString()
        val sel = content.selection
        val r = ffiInsertReference(text, sel.min.toUInt(), sel.max.toUInt(), reference)
        content.edit {
            replace(r.start.toInt(), r.end.toInt(), r.text)
            selection = TextRange(r.selStart.toInt(), r.selEnd.toInt())
        }
    }

    private fun startDraftLoop() {
        draftJob?.cancel()
        draftJob = viewModelScope.launch {
            while (isActive) {
                delay(DRAFT_INTERVAL_MS)
                val c = content.text.toString()
                if (c == lastDraft) continue
                lastDraft = c
                val id = _ui.value.id
                if (id == null) {
                    settings.newNoteDraft = title.text.toString() + DRAFT_SEPARATOR + c
                } else {
                    attempt { repo.saveDraft(id, c) }
                }
            }
        }
    }

    fun toggleTask(start: ULong, end: ULong, checked: Boolean) {
        val id = _ui.value.id ?: return
        viewModelScope.launch {
            attempt { repo.toggleTask(id, start, end, checked) }
            reload(keepFields = false)
        }
    }

    fun setColor(color: String) {
        _ui.update { it.copy(color = color) }
        val id = _ui.value.id ?: return
        viewModelScope.launch { attempt { repo.setColor(id, color) } }
    }

    fun togglePinned() {
        val pinned = !_ui.value.pinned
        _ui.update { it.copy(pinned = pinned) }
        val id = _ui.value.id ?: return
        viewModelScope.launch {
            attempt { repo.setPinned(id, pinned) }
            reload()
        }
    }

    /** ごみ箱へ（書きかけは保存してから） */
    fun trash() {
        draftJob?.cancel()
        viewModelScope.launch {
            save()
            val id = _ui.value.id
            if (id != null) attempt { repo.trash(id) }
            _ui.update { it.copy(closed = true) }
        }
    }

    /** 失敗したら画面に出す */
    private suspend fun attempt(f: suspend () -> Unit) {
        try {
            f()
        } catch (e: Exception) {
            _ui.update { it.copy(error = e.message) }
        }
    }

    fun dismissRemoteBanner() = _ui.update { it.copy(remoteUpdated = false) }

    /** 「＋」メニューの挿入（D-023）。整形表示中なら編集に切り替えて本文の末尾に入れる */
    fun insert(kind: SnippetKind) {
        startEditing()
        val text = content.text.toString()
        val sel = content.selection
        val r = insertSnippet(text, sel.min.toUInt(), sel.max.toUInt(), kind)
        content.edit {
            replace(r.start.toInt(), r.end.toInt(), r.text)
            selection = TextRange(r.selStart.toInt(), r.selEnd.toInt())
        }
    }

    override fun onCleared() {
        draftJob?.cancel()
    }

    companion object {
        const val DRAFT_INTERVAL_MS = 3_000L
        /** 新しい付箋の下書きのタイトルと本文の区切り */
        const val DRAFT_SEPARATOR = "\u0000"
    }
}
