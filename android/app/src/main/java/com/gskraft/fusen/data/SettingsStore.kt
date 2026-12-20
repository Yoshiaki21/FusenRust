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

    var token: String
        get() = prefs.getString(KEY_TOKEN, null)?.let { decrypt(it) } ?: ""
        set(value) {
            val v = value.trim()
            prefs.edit {
                if (v.isEmpty()) remove(KEY_TOKEN) else putString(KEY_TOKEN, encrypt(v))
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
        const val KEYSTORE = "AndroidKeyStore"
        const val KEY_ALIAS = "fusen_token_key"
        const val TRANSFORMATION = "AES/GCM/NoPadding"
        const val IV_LEN = 12
    }
}
