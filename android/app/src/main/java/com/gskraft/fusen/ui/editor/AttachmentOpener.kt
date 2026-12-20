package com.gskraft.fusen.ui.editor

import android.content.Context
import android.content.Intent
import android.text.format.Formatter
import android.widget.Toast
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Column
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Icon
import androidx.compose.material3.ListItem
import androidx.compose.material3.ListItemDefaults
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.painterResource
import androidx.core.content.FileProvider
import com.gskraft.fusen.FusenApplication
import com.gskraft.fusen.R
import com.gskraft.fusen.data.FusenRepository
import com.gskraft.fusen.ffi.AttachmentInfo
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.launch

/**
 * 添付の操作（docs/android-spec.md 7.4）。
 * - 開く: 他のアプリ（写真・PDF のビューアーなど）で開く。実体がなければサーバーから取得し、
 *   キャッシュに元の名前でコピーして FileProvider で渡す
 * - 長押し: 「開く」「保存」（SAF の CreateDocument）「添付を削除」を選ぶ
 */
class AttachmentOpener(
    private val context: Context,
    private val repo: FusenRepository,
    private val scope: CoroutineScope,
) {
    /** 開く準備をしている添付（取得中の表示） */
    var opening by mutableStateOf<String?>(null)
        private set

    /** 長押しで操作を選んでいる添付 */
    var actionsFor by mutableStateOf<AttachmentInfo?>(null)

    /** 保存先を選んでいる添付 */
    internal var saving: AttachmentInfo? = null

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
                toast("開けません: ${e.message}")
            } finally {
                opening = null
            }
        }
    }

    /** 本文の画像（`attachment://<id>`）をタップしたとき */
    fun openUrl(url: String) = withInfo(url, ::open)

    /** 本文の画像を長押ししたとき */
    fun showActionsForUrl(url: String) = withInfo(url) { actionsFor = it }

    private fun withInfo(url: String, f: (AttachmentInfo) -> Unit) {
        val id = url.removePrefix(SCHEME).takeIf { url.startsWith(SCHEME) } ?: return
        scope.launch {
            val a = runCatching { repo.attachment(id) }.getOrNull()
            if (a != null) f(a) else toast("添付の情報がまだ届いていません")
        }
    }

    internal fun saveTo(target: android.net.Uri) {
        val a = saving ?: return
        saving = null
        scope.launch {
            try {
                repo.saveAttachmentTo(a, target)
                toast("${a.fileName} を保存しました")
            } catch (e: Exception) {
                toast("保存できません: ${e.message}")
            }
        }
    }

    private fun toast(message: String) = Toast.makeText(context, message, Toast.LENGTH_SHORT).show()

    private companion object {
        const val SCHEME = "attachment://"
    }
}

/**
 * 添付の操作。[onDetach] は「添付を削除」を確かめた後に呼ぶ（付箋から外す）。
 * 長押しの選択肢のダイアログもここで出す
 */
@Composable
fun rememberAttachmentOpener(onDetach: ((AttachmentInfo) -> Unit)? = null): AttachmentOpener {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val opener = remember(context) {
        AttachmentOpener(context, (context.applicationContext as FusenApplication).repository, scope)
    }
    // 保存先を選ぶ（種類は選ぶ画面の絞り込みにしか使わないので、どの添付でも同じでよい）
    val create = rememberLauncherForActivityResult(ActivityResultContracts.CreateDocument("*/*")) { uri ->
        if (uri != null) opener.saveTo(uri)
    }
    var confirmDetach by remember { mutableStateOf<AttachmentInfo?>(null) }
    opener.actionsFor?.let { a ->
        AttachmentActionsDialog(
            a,
            canDetach = onDetach != null,
            onOpen = { opener.open(a) },
            onSave = {
                opener.saving = a
                create.launch(a.fileName)
            },
            onDetach = { confirmDetach = a },
            onDismiss = { opener.actionsFor = null },
        )
    }
    confirmDetach?.let { a ->
        AlertDialog(
            onDismissRequest = { confirmDetach = null },
            title = { Text("添付を削除") },
            text = { Text("「${a.fileName}」を付箋から外します。本文の参照も消えます（履歴には残ります）。") },
            confirmButton = {
                TextButton(onClick = {
                    confirmDetach = null
                    onDetach?.invoke(a)
                }) { Text("削除") }
            },
            dismissButton = { TextButton(onClick = { confirmDetach = null }) { Text("キャンセル") } },
        )
    }
    return opener
}

/** 長押しで出す添付の操作 */
@Composable
private fun AttachmentActionsDialog(
    a: AttachmentInfo,
    canDetach: Boolean,
    onOpen: () -> Unit,
    onSave: () -> Unit,
    onDetach: () -> Unit,
    onDismiss: () -> Unit,
) {
    val context = LocalContext.current
    AlertDialog(
        onDismissRequest = onDismiss,
        confirmButton = { TextButton(onClick = onDismiss) { Text("閉じる") } },
        title = { Text(a.fileName) },
        text = {
            Column {
                Text(Formatter.formatShortFileSize(context, a.size.toLong()))
                listOfNotNull(
                    Triple("開く", R.drawable.ic_open_in_new, onOpen),
                    Triple("保存", R.drawable.ic_download, onSave),
                    if (canDetach) Triple("添付を削除", R.drawable.ic_delete, onDetach) else null,
                ).forEach { (label, icon, action) ->
                    ListItem(
                        headlineContent = { Text(label) },
                        leadingContent = { Icon(painterResource(icon), contentDescription = null) },
                        colors = ListItemDefaults.colors(containerColor = Color.Transparent),
                        modifier = Modifier.clickable {
                            onDismiss()
                            action()
                        },
                    )
                }
            }
        },
    )
}
