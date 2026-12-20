package com.gskraft.fusen.ui.editor

import android.content.Context
import android.content.Intent
import android.widget.Toast
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.platform.LocalContext
import androidx.core.content.FileProvider
import com.gskraft.fusen.FusenApplication
import com.gskraft.fusen.data.FusenRepository
import com.gskraft.fusen.ffi.AttachmentInfo
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.launch

/**
 * 添付を他のアプリ（写真・PDF のビューアーなど）で開く（docs/android-spec.md 7.4）。
 * 実体がなければサーバーから取得し、キャッシュに元の名前でコピーして FileProvider で渡す
 */
class AttachmentOpener(
    private val context: Context,
    private val repo: FusenRepository,
    private val scope: CoroutineScope,
) {
    /** 開く準備をしている添付（取得中の表示） */
    var opening by mutableStateOf<String?>(null)
        private set

    fun open(a: AttachmentInfo) {
        if (opening != null) return
        opening = a.id
        scope.launch {
            try {
                val (file, mime) = repo.fileForOpening(a)
                val uri = FileProvider.getUriForFile(context, "${context.packageName}.files", file)
                val view = Intent(Intent.ACTION_VIEW)
                    .setDataAndType(uri, mime)
                    .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
                context.startActivity(Intent.createChooser(view, a.fileName))
            } catch (e: Exception) {
                Toast.makeText(context, "開けません: ${e.message}", Toast.LENGTH_LONG).show()
            } finally {
                opening = null
            }
        }
    }

    /** 本文の画像（`attachment://<id>`）をタップしたとき */
    fun openUrl(url: String) {
        val id = url.removePrefix("attachment://").takeIf { url.startsWith("attachment://") } ?: return
        scope.launch {
            val a = runCatching { repo.attachment(id) }.getOrNull()
            if (a != null) {
                open(a)
            } else {
                Toast.makeText(context, "添付の情報がまだ届いていません", Toast.LENGTH_SHORT).show()
            }
        }
    }
}

@Composable
fun rememberAttachmentOpener(): AttachmentOpener {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    return remember(context) {
        AttachmentOpener(context, (context.applicationContext as FusenApplication).repository, scope)
    }
}
