package com.gskraft.fusen.data

import android.content.Context
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.ImageDecoder
import android.net.ConnectivityManager
import android.net.Uri
import android.provider.OpenableColumns
import android.util.Log
import android.util.LruCache
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import com.gskraft.fusen.ffi.AttachmentInfo
import com.gskraft.fusen.ffi.DeviceOverview
import com.gskraft.fusen.ffi.DraftInfo
import com.gskraft.fusen.ffi.FfiException
import com.gskraft.fusen.ffi.FusenCore
import com.gskraft.fusen.ffi.NoteDetail
import com.gskraft.fusen.ffi.NoteFilter
import com.gskraft.fusen.ffi.NoteSummary
import com.gskraft.fusen.ffi.PurgeResult
import com.gskraft.fusen.ffi.RevisionInfo
import com.gskraft.fusen.ffi.SyncListener
import com.gskraft.fusen.ffi.SyncStateKind
import com.gskraft.fusen.ffi.SyncStatusInfo
import com.gskraft.fusen.ffi.checkConnection
import java.io.File
import java.security.MessageDigest
import java.util.UUID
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

/** 他のアプリの「共有」で受け取ったもの */
data class SharedContent(val subject: String?, val text: String?, val uris: List<Uri>)

/**
 * Rust の FusenCore への窓口。FFI の呼び出しは必ず Dispatchers.IO で行う（docs/android-spec.md 6.1）。
 * データは filesDir/fusen/（fusen.db と blobs/）。
 */
class FusenRepository(private val context: Context, private val settings: SettingsStore) {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)
    private val root = File(context.filesDir, "fusen")
    private val openLock = Mutex()
    private var core: FusenCore? = null
    /** 開いている core のデータの場所 */
    private var openedDir: String? = null

    private val _status = MutableStateFlow(
        SyncStatusInfo(SyncStateKind.NOT_CONFIGURED, null, 0u, null, null),
    )
    /** 同期の状態 */
    val status: StateFlow<SyncStatusInfo> = _status

    private val _changes = MutableSharedFlow<Unit>(extraBufferCapacity = 16)
    /** 付箋・端末の集合が変わった（一覧を読み直す合図） */
    val changes: SharedFlow<Unit> = _changes

    private val _remoteChanged = MutableSharedFlow<Set<String>>(extraBufferCapacity = 16)
    /** 他の端末の変更を取り込んだ付箋（編集中の付箋なら「他の端末で更新されました」を出す） */
    val remoteChanged: SharedFlow<Set<String>> = _remoteChanged

    private val listener = object : SyncListener {
        override fun onStatus(status: SyncStatusInfo) {
            _status.value = status
            _changes.tryEmit(Unit)
        }

        override fun onNotesChanged(changed: List<String>, newNotes: List<String>) {
            _remoteChanged.tryEmit(changed.toSet() + newNotes)
            _changes.tryEmit(Unit)
        }

        override fun onDevicesChanged() {
            _changes.tryEmit(Unit)
        }

        override fun onBlobsFetched() {
            _changes.tryEmit(Unit)
        }
    }

    /**
     * データの場所はサーバーごとに分ける（filesDir/fusen/servers/<URL のハッシュ>/）。
     * 別のサーバーにつなぎ替えたときに、前のサーバーの付箋や受付番号が混ざらないようにするため（D-026）
     */
    private fun dataDirFor(url: String): String {
        val normalized = url.trim().trimEnd('/').lowercase()
        if (normalized.isEmpty()) return File(root, "local").absolutePath
        val hash = MessageDigest.getInstance("SHA-256").digest(normalized.toByteArray())
            .take(8).joinToString("") { "%02x".format(it) }
        return File(File(root, "servers"), hash).absolutePath
    }

    /**
     * Phase B〜C の途中まで使っていた、サーバーで分けていない場所（filesDir/fusen/ の直下）を消す。
     * Android ではまだ付箋を編集できなかったので、未送信の版はなく、中身はサーバーから取り直せる
     */
    private fun removeLegacyData() {
        listOf("fusen.db", "fusen.db-wal", "fusen.db-shm", "blobs").map { File(root, it) }
            .filter { it.exists() }
            .forEach {
                Log.i(TAG, "古いデータの場所を消します: ${it.name}")
                it.deleteRecursively()
            }
    }

    /** 今の設定のサーバーの FusenCore（なければ開く。サーバーが変わっていたら開き直す） */
    suspend fun core(): FusenCore = openLock.withLock {
        val dir = dataDirFor(settings.serverUrl)
        val current = core
        if (current != null && openedDir == dir) return@withLock current
        withContext(Dispatchers.IO) {
            removeLegacyData()
            current?.let {
                it.stopSync()
                it.close()
            }
            FusenCore.open(dir).also { it.setMaxAttachmentMb(settings.maxAttachmentMb.toULong()) }
        }.also {
            core = it
            openedDir = dir
            _changes.tryEmit(Unit)
        }
    }

    suspend fun noteCount(): UInt = withContext(Dispatchers.IO) { core().noteCount() }

    /** 一覧（更新が新しい順）。検索語と端末の絞り込みつき */
    suspend fun listNotes(query: String, filter: NoteFilter): List<NoteSummary> =
        withContext(Dispatchers.IO) { core().listNotes(query, filter) }

    /** ごみ箱の付箋 */
    suspend fun listTrash(): List<NoteSummary> = withContext(Dispatchers.IO) { core().listTrash() }

    suspend fun getNote(id: String): NoteDetail = io { getNote(id) }

    /** 新しい付箋を作る（空なら作らない。呼び出し側で判定する）。ID を返す */
    suspend fun createNote(title: String, content: String, color: String, pinned: Boolean): String =
        changed { createNote(title, content, color, pinned) }

    /** 編集を保存する。版を作ったら true */
    suspend fun saveNote(id: String, title: String, content: String, baseOp: String?): Boolean =
        changed { saveNote(id, title, content, baseOp) }

    suspend fun toggleTask(id: String, start: ULong, end: ULong, checked: Boolean): Boolean =
        changed { toggleTask(id, start, end, checked) }

    suspend fun setColor(id: String, color: String) = changed { setColor(id, color) }

    suspend fun trash(id: String) = changed { trashNote(id) }

    suspend fun restore(id: String) = changed { restoreNote(id) }

    suspend fun setPinned(id: String, pinned: Boolean) = changed { setPinned(id, pinned) }

    suspend fun saveDraft(id: String, content: String) = io { saveDraft(id, content) }

    suspend fun clearDraft(id: String) = io { clearDraft(id) }

    suspend fun drafts(): List<DraftInfo> = io { drafts() }

    // ------------------------------------------------------------------
    // 添付（docs/android-spec.md 7.4）
    // ------------------------------------------------------------------

    /**
     * 他のアプリの content:// の URI（写真の選択・カメラ・ファイルの選択）を添付として取り込む（版は作らない）。
     * 一時ファイルにコピーしてから Rust に渡す（大きなファイルをバイト列で渡さないため）
     */
    suspend fun importUri(noteId: String, uri: Uri, fallbackName: String): AttachmentInfo =
        withContext(Dispatchers.IO) {
            var name = displayName(uri) ?: fallbackName
            val dir = File(context.cacheDir, "import").apply { mkdirs() }
            val tmp = File(dir, UUID.randomUUID().toString())
            try {
                val type = context.contentResolver.getType(uri)
                if (type in CONVERT_TO_JPEG) {
                    // デスクトップと Android の本文で表示できる形式（PNG / JPEG / JXL）にそろえる
                    val bitmap = ImageDecoder.decodeBitmap(ImageDecoder.createSource(context.contentResolver, uri))
                    tmp.outputStream().use { bitmap.compress(Bitmap.CompressFormat.JPEG, JPEG_QUALITY, it) }
                    name = name.substringBeforeLast('.') + ".jpg"
                } else {
                    val input = context.contentResolver.openInputStream(uri)
                        ?: throw IllegalStateException("ファイルを開けません")
                    input.use { i -> tmp.outputStream().use { o -> i.copyTo(o) } }
                }
                core().importAttachment(noteId, tmp.absolutePath, name).also {
                    // カメラで撮ってもらった写真（自分の FileProvider の camera/）は取り込んだら要らない
                    if (uri.authority == "${context.packageName}.files" && uri.pathSegments.firstOrNull() == "camera") {
                        uri.lastPathSegment?.let { File(File(context.cacheDir, "camera"), it).delete() }
                    }
                }
            } finally {
                tmp.delete()
            }
        }

    /** URI の表示名（ファイル名） */
    private fun displayName(uri: Uri): String? =
        context.contentResolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)
            ?.use { c -> if (c.moveToFirst()) c.getString(0) else null }
            ?.takeIf { it.isNotBlank() }

    /** 取り込んだ添付を付箋の末尾に付ける（整形表示中。attach 版を作る） */
    suspend fun attachToNote(noteId: String, attachmentId: String) =
        changed { attachToNote(noteId, attachmentId) }

    suspend fun attachments(noteId: String): List<AttachmentInfo> = io { attachments(noteId) }

    /** 添付を付箋から外す（本文の参照も消す。detach 版を作る） */
    suspend fun detachAttachment(noteId: String, attachmentId: String) =
        changed { detachAttachment(noteId, attachmentId) }

    /** 添付の実体を、SAF で選んだ場所（content:// の URI）に書き出す。なければサーバーから取得する */
    suspend fun saveAttachmentTo(info: AttachmentInfo, target: Uri) = withContext(Dispatchers.IO) {
        val src = File(core().fetchAttachment(info.id))
        val out = context.contentResolver.openOutputStream(target)
            ?: throw IllegalStateException("書き込み先を開けません")
        out.use { o -> src.inputStream().use { it.copyTo(o) } }
    }

    /**
     * 他のアプリの「共有」から新しい付箋を作る（docs/android-spec.md 7.5）。
     * 文字は本文に、ファイルは添付にして本文の末尾に参照を足す。作った付箋の ID を返す
     */
    suspend fun createFromShare(share: SharedContent): String {
        val title = share.subject?.trim().orEmpty()
        val text = share.text?.trim().orEmpty()
        val id = createNote(title, text, "yellow", false)
        if (share.uris.isEmpty()) return id
        val refs = share.uris.mapIndexed { i, uri -> importUri(id, uri, "shared-${i + 1}").reference }
        val content = (listOf(text).filter { it.isNotEmpty() } + refs).joinToString("\n\n") + "\n"
        saveNote(id, title, content, getNote(id).opId)
        return id
    }

    /** 共有で受け取ったもの（MainActivity が入れ、FusenApp が付箋にする） */
    val pendingShare = MutableStateFlow<SharedContent?>(null)

    /** 添付 1 つ（メタデータがまだ届いていなければ null） */
    suspend fun attachment(attachmentId: String): AttachmentInfo? = io { attachment(attachmentId) }

    /** 縮小した画像（メモリにも少し覚える）。実体がなければサーバーから取得する。読めなければ null */
    suspend fun image(attachmentId: String, maxPx: Int): ImageBitmap? {
        val key = "$attachmentId@$maxPx"
        images.get(key)?.let { return it }
        return withContext(Dispatchers.IO) {
            try {
                val c = core()
                val path = c.imagePreview(attachmentId, maxPx.toUInt()) ?: run {
                    c.fetchAttachment(attachmentId)
                    c.imagePreview(attachmentId, maxPx.toUInt())
                } ?: return@withContext null
                BitmapFactory.decodeFile(path)?.asImageBitmap()?.also { images.put(key, it) }
            } catch (e: FfiException) {
                Log.w(TAG, "画像を表示できません: $attachmentId", e)
                null
            }
        }
    }

    /**
     * 添付を他のアプリで開くためのファイルと MIME（キャッシュに元の名前でコピーする。FileProvider で渡す）。
     * 実体がなければサーバーから取得する。JXL は Android のアプリで開けないので PNG に変換して渡す
     */
    suspend fun fileForOpening(info: AttachmentInfo): Pair<File, String> = withContext(Dispatchers.IO) {
        val c = core()
        val src = File(c.fetchAttachment(info.id))
        val dir = File(File(context.cacheDir, "open"), info.id).apply { mkdirs() }
        val name = info.fileName.replace('/', '_').ifBlank { "file" }
        if (info.mime == "image/jxl") {
            val png = c.imagePreview(info.id, OPEN_JXL_MAX_PX.toUInt())
                ?: throw IllegalStateException("画像を変換できません")
            File(dir, name.substringBeforeLast('.') + ".png").also { if (!it.exists()) File(png).copyTo(it) } to
                "image/png"
        } else {
            File(dir, name).also { if (!it.exists()) src.copyTo(it) } to info.mime
        }
    }

    init {
        // 前回までに残ったカメラの写真・開くためのコピーを消す（1 日以上前のもの）
        scope.launch {
            val limit = System.currentTimeMillis() - CACHE_KEEP_MS
            listOf("camera", "open", "import").map { File(context.cacheDir, it) }.forEach { dir ->
                dir.listFiles()?.filter { it.lastModified() < limit }?.forEach { it.deleteRecursively() }
            }
        }
    }

    /** 縮小した画像のメモリ上のキャッシュ（バイト数で数える） */
    private val images = object : LruCache<String, ImageBitmap>(IMAGE_CACHE_BYTES) {
        override fun sizeOf(key: String, value: ImageBitmap) = value.width * value.height * 4
    }

    private suspend fun <T> io(f: FusenCore.() -> T): T = withContext(Dispatchers.IO) { core().f() }

    /** 付箋を変える呼び出し（終わったら一覧に読み直しを知らせる） */
    private suspend fun <T> changed(f: FusenCore.() -> T): T = io(f).also { _changes.tryEmit(Unit) }

    /** 絞り込みのチップに出す端末 */
    suspend fun deviceOverview(): DeviceOverview =
        withContext(Dispatchers.IO) { core().deviceOverview() }

    /** 前面にあって WebSocket で同期しているか（バックグラウンドの定期実行はその間は何もしない） */
    @Volatile
    private var foreground = false

    /** 前面に来た: 同期を始める（設定が空なら「未設定」になる） */
    fun onForeground() {
        foreground = true
        scope.launch {
            runCatching { core().startSync(settings.serverUrl, settings.token, prefetchAllowed(), listener) }
                .onFailure { Log.e(TAG, "同期を始められません", it) }
        }
    }

    /** バックグラウンドに回った: WebSocket を切る（常駐しない） */
    fun onBackground() {
        foreground = false
        scope.launch { core?.stopSync() }
    }

    /** 画像を先に取得してよいか（設定が「Wi-Fi のときだけ」なら、従量制でない回線のときだけ） */
    private fun prefetchAllowed(): Boolean {
        if (!settings.prefetchWifiOnly) return true
        val cm = context.getSystemService(ConnectivityManager::class.java) ?: return false
        return !cm.isActiveNetworkMetered
    }

    /**
     * 1 回だけ同期する（WorkManager の定期実行。docs/android-spec.md 8 章）。
     * 前面で同期している間は何もしない。失敗したら false（WorkManager に再試行させる）
     */
    suspend fun syncInBackground(): Boolean = withContext(Dispatchers.IO) {
        if (foreground || settings.serverUrl.isBlank() || settings.token.isBlank()) return@withContext true
        try {
            val c = core()
            val n = c.syncOnce(settings.serverUrl, settings.token, prefetchAllowed())
            _status.value = c.syncStatus()
            Log.i(TAG, "バックグラウンドで同期しました（変わった付箋 $n 枚）")
            true
        } catch (e: FfiException) {
            Log.w(TAG, "バックグラウンドで同期できません", e)
            core?.let { _status.value = it.syncStatus() }
            false
        }
    }

    /** 設定の「画像の先読み」「添付の上限」を変えた */
    fun applyOptions() {
        scope.launch {
            core().setMaxAttachmentMb(settings.maxAttachmentMb.toULong())
            if (foreground) onForeground()
        }
    }

    // ------------------------------------------------------------------
    // 履歴・ごみ箱（docs/android-spec.md 7.6・7.7）
    // ------------------------------------------------------------------

    suspend fun history(id: String): List<RevisionInfo> = io { history(id) }

    /** 過去の版に戻す（revert 版を作る） */
    suspend fun revert(id: String, rev: Long) = changed { revertNote(id, rev) }

    /** ごみ箱の付箋を完全に削除する（未送信の版がある付箋は残す） */
    suspend fun purge(ids: List<String>): PurgeResult = changed { purgeNotes(ids) }

    suspend fun emptyTrash(): PurgeResult = changed { emptyTrash() }

    /** 設定を保存して接続し直す */
    fun applySettings(url: String, token: String) {
        // 前の URL のままで、サーバーで分けていなかった頃のトークンを移してから URL を変える
        settings.tokenFor(settings.serverUrl)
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
            Result.success(checkConnection(url, token.ifBlank { settings.tokenFor(url) }))
        } catch (e: FfiException) {
            Result.failure(e)
        }
    }

    private companion object {
        const val TAG = "FusenRepository"
        const val IMAGE_CACHE_BYTES = 32 * 1024 * 1024
        /** 本文に表示できない画像の形式（JPEG に変換してから添付する） */
        val CONVERT_TO_JPEG = setOf("image/heic", "image/heif", "image/avif", "image/webp")
        const val JPEG_QUALITY = 90
        /** JXL を開くときに PNG にする大きさの上限（ピクセル） */
        const val OPEN_JXL_MAX_PX = 4096
        /** キャッシュの一時ファイルを残す時間 */
        const val CACHE_KEEP_MS = 24 * 60 * 60 * 1000L
    }
}
