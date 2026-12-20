package com.gskraft.fusen.data

import android.content.Context
import android.os.Build
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import android.util.Base64
import androidx.core.content.edit
import java.security.KeyStore
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow

/** テーマの選び方 */
enum class ThemeMode(val key: String, val label: String) {
    System("system", "システム"),
    Light("light", "ライト"),
    Dark("dark", "ダーク"),
    ;

    companion object {
        fun fromKey(key: String?) = entries.firstOrNull { it.key == key } ?: System
    }
}

/**
 * 設定の保存。トークンは Android Keystore の鍵（AES-GCM）で暗号化して保存する（docs/android-spec.md 7.8）。
 * トークンはログや画面に全文を出さない。
 */
class SettingsStore(context: Context) {
    private val prefs = context.getSharedPreferences("settings", Context.MODE_PRIVATE)

    var serverUrl: String
        get() = prefs.getString(KEY_URL, "") ?: ""
        set(value) = prefs.edit { putString(KEY_URL, value.trim()) }

    /**
     * 今のサーバー URL のトークン。トークンはサーバーごとに覚える（試験用サーバーと本番を行き来しても入れ直さなくてよいように）
     */
    var token: String
        get() = tokenFor(serverUrl)
        set(value) {
            migrateToken()
            val v = value.trim()
            val key = tokenKey(serverUrl)
            prefs.edit {
                if (v.isEmpty()) remove(key) else putString(key, encrypt(v))
            }
        }

    /** `url` のサーバーに保存してあるトークン（なければ空） */
    fun tokenFor(url: String): String {
        migrateToken()
        return prefs.getString(tokenKey(url), null)?.let { decrypt(it) } ?: ""
    }

    /** サーバーごとのトークンの保存キー（URL の正規化は FusenRepository のデータの場所と同じ） */
    private fun tokenKey(url: String): String {
        val normalized = url.trim().trimEnd('/').lowercase()
        val hash = java.security.MessageDigest.getInstance("SHA-256").digest(normalized.toByteArray())
            .take(8).joinToString("") { "%02x".format(it) }
        return "$KEY_TOKEN:$hash"
    }

    /** サーバーで分けていなかった頃のトークンを、今の URL のものとして移す */
    private fun migrateToken() {
        val old = prefs.getString(KEY_TOKEN, null) ?: return
        prefs.edit {
            putString(tokenKey(serverUrl), old)
            remove(KEY_TOKEN)
        }
    }

    /** 一覧の端末の絞り込みで選んでいる端末キー（アプリを閉じても覚えておく。docs/android-spec.md 7.2） */
    var filterDeviceKeys: Set<String>
        get() = prefs.getStringSet(KEY_FILTER_DEVICES, emptySet())?.toSet() ?: emptySet()
        set(value) = prefs.edit { putStringSet(KEY_FILTER_DEVICES, value) }

    /** 一覧の絞り込みで「どこにも貼っていない」を選んでいるか */
    var filterUnplaced: Boolean
        get() = prefs.getBoolean(KEY_FILTER_UNPLACED, false)
        set(value) = prefs.edit { putBoolean(KEY_FILTER_UNPLACED, value) }

    private val _grid = MutableStateFlow(prefs.getBoolean(KEY_GRID, true))
    /** 一覧をグリッドで出すか（false ならリスト。一覧のボタンと設定の両方で変える） */
    val grid: StateFlow<Boolean> = _grid

    var gridLayout: Boolean
        get() = _grid.value
        set(value) {
            prefs.edit { putBoolean(KEY_GRID, value) }
            _grid.value = value
        }

    private val _theme = MutableStateFlow(ThemeMode.fromKey(prefs.getString(KEY_THEME, null)))
    /** テーマ（システムに合わせる / ライト / ダーク） */
    val theme: StateFlow<ThemeMode> = _theme

    fun setTheme(mode: ThemeMode) {
        prefs.edit { putString(KEY_THEME, mode.key) }
        _theme.value = mode
    }

    /** 画像の先読みを Wi-Fi（従量制でない回線）のときだけにするか */
    var prefetchWifiOnly: Boolean
        get() = prefs.getBoolean(KEY_PREFETCH_WIFI, true)
        set(value) = prefs.edit { putBoolean(KEY_PREFETCH_WIFI, value) }

    /** 添付 1 ファイルの上限（MB。デスクトップの既定と同じ 500） */
    var maxAttachmentMb: Int
        get() = prefs.getInt(KEY_MAX_ATTACHMENT, DEFAULT_MAX_ATTACHMENT_MB)
        set(value) = prefs.edit { putInt(KEY_MAX_ATTACHMENT, value) }

    /** この端末の名前（表示用。サーバーの端末名はトークンを発行したときの名前） */
    var deviceName: String
        get() = prefs.getString(KEY_DEVICE_NAME, null) ?: Build.MODEL
        set(value) = prefs.edit { putString(KEY_DEVICE_NAME, value.trim()) }

    /**
     * まだ版を作っていない新しい付箋の下書き（「タイトル\u0000本文」）。
     * 付箋は書き終えてから作るので、core の下書き（付箋ごと）には置けない
     */
    var newNoteDraft: String?
        get() = prefs.getString(KEY_NEW_DRAFT, null)
        set(value) = prefs.edit { if (value == null) remove(KEY_NEW_DRAFT) else putString(KEY_NEW_DRAFT, value) }

    /** 画面に出すトークン（先頭だけ） */
    fun maskedToken(): String {
        val t = token
        return if (t.length <= 8) "•".repeat(t.length) else t.take(8) + "…"
    }

    private fun key(): SecretKey {
        val ks = KeyStore.getInstance(KEYSTORE).apply { load(null) }
        (ks.getEntry(KEY_ALIAS, null) as? KeyStore.SecretKeyEntry)?.let { return it.secretKey }
        val gen = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, KEYSTORE)
        gen.init(
            KeyGenParameterSpec.Builder(
                KEY_ALIAS,
                KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT,
            )
                .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
                .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
                .setKeySize(256)
                .build(),
        )
        return gen.generateKey()
    }

    /** 「IV（12 バイト）＋暗号文」を Base64 にする */
    private fun encrypt(plain: String): String {
        val cipher = Cipher.getInstance(TRANSFORMATION)
        cipher.init(Cipher.ENCRYPT_MODE, key())
        val out = cipher.iv + cipher.doFinal(plain.toByteArray(Charsets.UTF_8))
        return Base64.encodeToString(out, Base64.NO_WRAP)
    }

    /** 復号できない（鍵が作り直された、など）ときは null（トークンを入れ直してもらう） */
    private fun decrypt(stored: String): String? = runCatching {
        val bytes = Base64.decode(stored, Base64.NO_WRAP)
        val cipher = Cipher.getInstance(TRANSFORMATION)
        cipher.init(Cipher.DECRYPT_MODE, key(), GCMParameterSpec(128, bytes, 0, IV_LEN))
        String(cipher.doFinal(bytes, IV_LEN, bytes.size - IV_LEN), Charsets.UTF_8)
    }.getOrNull()

    private companion object {
        const val KEY_URL = "server_url"
        const val KEY_TOKEN = "token_encrypted"
        const val KEY_FILTER_DEVICES = "filter_device_keys"
        const val KEY_FILTER_UNPLACED = "filter_unplaced"
        const val KEY_GRID = "grid_layout"
        const val KEY_NEW_DRAFT = "new_note_draft"
        const val KEY_THEME = "theme"
        const val KEY_PREFETCH_WIFI = "prefetch_wifi_only"
        const val KEY_MAX_ATTACHMENT = "max_attachment_mb"
        const val KEY_DEVICE_NAME = "device_name"
        const val DEFAULT_MAX_ATTACHMENT_MB = 500
        const val KEYSTORE = "AndroidKeyStore"
        const val KEY_ALIAS = "fusen_token_key"
        const val TRANSFORMATION = "AES/GCM/NoPadding"
        const val IV_LEN = 12
    }
}
