package com.gskraft.fusen.data

import android.content.Context
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import android.util.Base64
import androidx.core.content.edit
import java.security.KeyStore
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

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

    /** 一覧をグリッドで出すか（false ならリスト） */
    var gridLayout: Boolean
        get() = prefs.getBoolean(KEY_GRID, true)
        set(value) = prefs.edit { putBoolean(KEY_GRID, value) }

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
        const val KEYSTORE = "AndroidKeyStore"
        const val KEY_ALIAS = "fusen_token_key"
        const val TRANSFORMATION = "AES/GCM/NoPadding"
        const val IV_LEN = 12
    }
}
