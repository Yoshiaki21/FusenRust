package com.gskraft.fusen.ui.editor

import android.content.Intent
import android.text.format.DateUtils
import android.text.format.Formatter
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.PickVisualMediaRequest
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.combinedClickable
import androidx.compose.material3.ListItemDefaults
import androidx.compose.material3.ListItem
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.text.style.TextOverflow
import androidx.core.content.FileProvider
import java.io.File
import java.text.SimpleDateFormat
import java.util.Date
import java.util.Locale
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.defaultMinSize
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.input.OutputTransformation
import androidx.compose.foundation.text.input.TextFieldLineLimits
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LifecycleEventEffect
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.gskraft.fusen.R
import com.gskraft.fusen.ffi.AttachmentInfo
import com.gskraft.fusen.ffi.SnippetKind
import com.gskraft.fusen.ui.history.HistoryScreen
import com.gskraft.fusen.ui.notes.DeviceDot
import com.gskraft.fusen.ui.theme.DeviceColors
import com.gskraft.fusen.ui.theme.LocalDarkTheme
import com.gskraft.fusen.ui.theme.NoteColors

/** 編集画面（全画面。docs/android-spec.md 7.3） */
@Composable
fun EditorScreen(vm: EditorViewModel, onClosed: () -> Unit) {
    val ui by vm.ui.collectAsStateWithLifecycle()
    val dark = LocalDarkTheme.current
    val bg = NoteColors.background(ui.color, dark)
    val fg = NoteColors.content(dark)

    LaunchedEffect(ui.closed) { if (ui.closed) onClosed() }
    BackHandler { vm.close() }
    // アプリが裏に回ったら版を作る（デスクトップの「フォーカスが外れたら保存」に当たる）
    LifecycleEventEffect(Lifecycle.Event.ON_STOP) { vm.onBackground() }

    Surface(color = bg, contentColor = fg, modifier = Modifier.fillMaxSize()) {
        Column(Modifier.fillMaxSize().statusBarsPadding().navigationBarsPadding().imePadding()) {
            TopBar(vm, ui, fg)
            if (ui.remoteUpdated) {
                Row(
                    Modifier.fillMaxWidth().background(MaterialTheme.colorScheme.tertiaryContainer)
                        .padding(start = 16.dp, end = 4.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Text(
                        "他の端末で更新されました（保存すると競合として残ります）",
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onTertiaryContainer,
                        modifier = Modifier.weight(1f),
                    )
                    TextButton(onClick = vm::dismissRemoteBanner) {
                        Text("閉じる", color = MaterialTheme.colorScheme.onTertiaryContainer)
                    }
                }
            }
            if (ui.busy) LinearProgressIndicator(Modifier.fillMaxWidth())
            ui.error?.let {
                Text(
                    it,
                    color = MaterialTheme.colorScheme.error,
                    style = MaterialTheme.typography.bodySmall,
                    modifier = Modifier.padding(horizontal = 16.dp),
                )
            }
            Body(vm, ui, fg, Modifier.weight(1f))
            BottomBar(vm, ui, fg)
        }
    }
    val id = ui.id
    if (ui.showHistory && id != null) {
        HistoryScreen(
            vm.repository,
            id,
            onClose = { vm.closeHistory(reverted = false) },
            onReverted = { vm.closeHistory(reverted = true) },
        )
    }
}

@Composable
private fun TopBar(vm: EditorViewModel, ui: EditorUi, fg: Color) {
    var showDevices by remember { mutableStateOf(false) }
    val colors = remember(ui.devices) { DeviceColors.assign(ui.devices.map { it.deviceKey }) }
    Row(Modifier.fillMaxWidth().padding(4.dp), verticalAlignment = Alignment.CenterVertically) {
        IconButton(onClick = vm::close) {
            Icon(painterResource(R.drawable.ic_arrow_back), contentDescription = "戻る")
        }
        Spacer(Modifier.weight(1f))
        if (ui.deviceKeys.isNotEmpty()) {
            Row(
                Modifier.clip(CircleShape).clickable { showDevices = true }.padding(8.dp),
                horizontalArrangement = Arrangement.spacedBy((-4).dp),
            ) {
                ui.deviceKeys.take(4).forEach { key ->
                    val d = ui.devices.firstOrNull { it.deviceKey == key }
                    DeviceDot(d?.name ?: "?", colors[key] ?: DeviceColors.unknown, size = 24)
                }
            }
        }
        IconButton(onClick = vm::togglePinned) {
            Icon(
                painterResource(if (ui.pinned) R.drawable.ic_push_pin_fill1 else R.drawable.ic_push_pin),
                contentDescription = if (ui.pinned) "ピン留めを外す" else "ピン留め",
            )
        }
    }
    if (showDevices) {
        AlertDialog(
            onDismissRequest = { showDevices = false },
            confirmButton = { TextButton(onClick = { showDevices = false }) { Text("閉じる") } },
            title = { Text("貼ってある端末") },
            text = {
                Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    ui.deviceKeys.forEach { key ->
                        val d = ui.devices.firstOrNull { it.deviceKey == key }
                        Row(verticalAlignment = Alignment.CenterVertically) {
                            DeviceDot(d?.name ?: "?", colors[key] ?: DeviceColors.unknown, size = 24)
                            Spacer(Modifier.width(12.dp))
                            Text(if (d?.isSelf == true) "このAndroid" else d?.name ?: "（不明な端末）")
                        }
                    }
                }
            },
        )
    }
}

@Composable
private fun Body(vm: EditorViewModel, ui: EditorUi, fg: Color, modifier: Modifier) {
    val imageOpener = rememberAttachmentOpener(onDetach = vm::detach)
    val focus = remember { FocusRequester() }
    val body = MaterialTheme.typography.bodyLarge.copy(color = fg)
    val accent = MaterialTheme.colorScheme.primary
    // 本文の下の空いたところをタップしても、編集を始める（編集中なら本文の末尾にカーソル）
    Column(
        modifier
            .fillMaxWidth()
            .clickable(
                interactionSource = remember { MutableInteractionSource() },
                indication = null,
            ) {
                if (ui.editing) {
                    vm.content.edit { selection = TextRange(length) }
                    focus.requestFocus()
                } else {
                    vm.startEditing()
                }
            }
            .verticalScroll(rememberScrollState())
            .padding(horizontal = 20.dp),
    ) {
        BasicTextField(
            state = vm.title,
            lineLimits = TextFieldLineLimits.SingleLine,
            textStyle = MaterialTheme.typography.titleLarge.copy(color = fg, fontWeight = FontWeight.Bold),
            cursorBrush = SolidColor(fg),
            modifier = Modifier.fillMaxWidth().padding(vertical = 8.dp),
            decorator = { inner ->
                Box {
                    if (vm.title.text.isEmpty()) {
                        Text(
                            "タイトル",
                            style = MaterialTheme.typography.titleLarge,
                            color = fg.copy(alpha = 0.45f),
                        )
                    }
                    inner()
                }
            },
        )
        if (ui.editing) {
            LaunchedEffect(Unit) { focus.requestFocus() }
            BasicTextField(
                state = vm.content,
                textStyle = body,
                cursorBrush = SolidColor(fg),
                outputTransformation = remember(accent, fg) { markdownHighlight(accent, fg) },
                modifier = Modifier
                    .fillMaxWidth()
                    .defaultMinSize(minHeight = 240.dp)
                    .focusRequester(focus),
                decorator = { inner ->
                    Box {
                        if (vm.content.text.isEmpty()) {
                            Text("メモを入力", style = body.copy(color = fg.copy(alpha = 0.45f)))
                        }
                        inner()
                    }
                },
            )
        } else {
            // 本文をタップすると編集（チェックボックスとリンクはそれぞれの操作）
            Box(
                Modifier
                    .fillMaxWidth()
                    .clickable(
                        interactionSource = remember { MutableInteractionSource() },
                        indication = null,
                        onClick = vm::startEditing,
                    ),
            ) {
                if (ui.loaded && ui.blocks.isEmpty()) {
                    Text("メモを入力", style = body.copy(color = fg.copy(alpha = 0.45f)))
                }
                MarkdownView(
                    ui.blocks,
                    fg,
                    vm::toggleTask,
                    onImageClick = imageOpener::openUrl,
                    onImageLongClick = imageOpener::showActionsForUrl,
                )
            }
        }
        AttachmentChips(ui, vm.content.text.toString(), fg, vm::detach)
        Spacer(Modifier.size(24.dp))
    }
}

/**
 * 本文の下の添付のチップ（本文に画像として出ていないもの。docs/android-spec.md 7.4）。
 * タップで他のアプリで開く（実体がなければ取得してから）
 */
@Composable
private fun AttachmentChips(ui: EditorUi, content: String, fg: Color, onDetach: (AttachmentInfo) -> Unit) {
    val chips = ui.attachments.filter { !(it.isImage && content.contains("attachment://${it.id}")) }
    if (chips.isEmpty()) return
    val context = LocalContext.current
    val opener = rememberAttachmentOpener(onDetach)
    FlowRow(
        Modifier.fillMaxWidth().padding(top = 16.dp),
        horizontalArrangement = Arrangement.spacedBy(8.dp),
        verticalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        chips.forEach { a ->
            // 長押しを受けるため、AssistChip ではなく同じ見た目の枠で作る
            Row(
                Modifier
                    .clip(RoundedCornerShape(8.dp))
                    .border(1.dp, fg.copy(alpha = 0.35f), RoundedCornerShape(8.dp))
                    .combinedClickable(onClick = { opener.open(a) }, onLongClick = { opener.actionsFor = a })
                    .padding(horizontal = 8.dp, vertical = 6.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                if (opener.opening == a.id) {
                    CircularProgressIndicator(Modifier.size(18.dp), strokeWidth = 2.dp, color = fg)
                } else {
                    Icon(
                        painterResource(if (a.isImage) R.drawable.ic_image else R.drawable.ic_attach_file),
                        contentDescription = null,
                        tint = fg,
                        modifier = Modifier.size(18.dp),
                    )
                }
                Spacer(Modifier.width(6.dp))
                Text(
                    "${a.fileName}（${Formatter.formatShortFileSize(context, a.size.toLong())}）",
                    style = MaterialTheme.typography.labelLarge,
                    color = fg,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
            }
        }
    }
}

/** 付箋の添付の一覧（︙ の「添付ファイル」）。タップで他のアプリで開く */
@Composable
private fun AttachmentsDialog(
    attachments: List<AttachmentInfo>,
    onDetach: (AttachmentInfo) -> Unit,
    onDismiss: () -> Unit,
) {
    val context = LocalContext.current
    val opener = rememberAttachmentOpener(onDetach)
    AlertDialog(
        onDismissRequest = onDismiss,
        confirmButton = { TextButton(onClick = onDismiss) { Text("閉じる") } },
        title = { Text("添付ファイル") },
        // 長押しで「保存」「添付を削除」
        text = {
            Column(Modifier.verticalScroll(rememberScrollState())) {
                attachments.forEach { a ->
                    ListItem(
                        headlineContent = { Text(a.fileName, maxLines = 2, overflow = TextOverflow.Ellipsis) },
                        supportingContent = {
                            Text(
                                Formatter.formatShortFileSize(context, a.size.toLong()) +
                                    if (a.available) "" else "・未取得",
                            )
                        },
                        leadingContent = {
                            if (opener.opening == a.id) {
                                CircularProgressIndicator(Modifier.size(24.dp), strokeWidth = 2.dp)
                            } else {
                                Icon(
                                    painterResource(if (a.isImage) R.drawable.ic_image else R.drawable.ic_attach_file),
                                    contentDescription = null,
                                )
                            }
                        },
                        colors = ListItemDefaults.colors(containerColor = Color.Transparent),
                        modifier = Modifier.combinedClickable(
                            onClick = { opener.open(a) },
                            onLongClick = { opener.actionsFor = a },
                        ),
                    )
                }
            }
        },
    )
}

@Composable
private fun BottomBar(vm: EditorViewModel, ui: EditorUi, fg: Color) {
    var plusMenu by remember { mutableStateOf(false) }
    var palette by remember { mutableStateOf(false) }
    var more by remember { mutableStateOf(false) }
    var showAttachments by remember { mutableStateOf(false) }
    val context = LocalContext.current
    if (showAttachments) AttachmentsDialog(ui.attachments, vm::detach, onDismiss = { showAttachments = false })
    // 写真を選ぶ（Photo Picker。権限は要らない）
    val pickImage = rememberLauncherForActivityResult(ActivityResultContracts.PickVisualMedia()) { uri ->
        if (uri != null) vm.addAttachment(uri, "image.jpg")
    }
    // カメラで撮る（キャッシュの camera/ に書いてもらう。CAMERA の権限は宣言しないので要らない）
    var cameraFile by rememberSaveable { mutableStateOf<String?>(null) }
    val takePicture = rememberLauncherForActivityResult(ActivityResultContracts.TakePicture()) { ok ->
        val f = cameraFile?.let(::File)
        if (ok && f != null && f.length() > 0) {
            vm.addAttachment(FileProvider.getUriForFile(context, "${context.packageName}.files", f), f.name)
        }
    }
    // ファイルを選ぶ（SAF）
    val pickFile = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri ->
        if (uri != null) vm.addAttachment(uri, "file")
    }
    Row(Modifier.fillMaxWidth().padding(horizontal = 4.dp), verticalAlignment = Alignment.CenterVertically) {
        Box {
            IconButton(onClick = { plusMenu = true }) {
                Icon(painterResource(R.drawable.ic_add), contentDescription = "挿入")
            }
            DropdownMenu(expanded = plusMenu, onDismissRequest = { plusMenu = false }) {
                DropdownMenuItem(
                    text = { Text("画像を挿入") },
                    leadingIcon = { Icon(painterResource(R.drawable.ic_image), contentDescription = null) },
                    onClick = {
                        plusMenu = false
                        pickImage.launch(PickVisualMediaRequest(ActivityResultContracts.PickVisualMedia.ImageOnly))
                    },
                )
                DropdownMenuItem(
                    text = { Text("写真を撮る") },
                    leadingIcon = { Icon(painterResource(R.drawable.ic_photo_camera), contentDescription = null) },
                    onClick = {
                        plusMenu = false
                        val dir = File(context.cacheDir, "camera").apply { mkdirs() }
                        val stamp = SimpleDateFormat("yyyyMMdd_HHmmss", Locale.US).format(Date())
                        val f = File(dir, "IMG_$stamp.jpg")
                        cameraFile = f.absolutePath
                        takePicture.launch(FileProvider.getUriForFile(context, "${context.packageName}.files", f))
                    },
                )
                DropdownMenuItem(
                    text = { Text("ファイルを添付") },
                    leadingIcon = { Icon(painterResource(R.drawable.ic_attach_file), contentDescription = null) },
                    onClick = {
                        plusMenu = false
                        pickFile.launch(arrayOf("*/*"))
                    },
                )
                HorizontalDivider()
                listOf(
                    Triple("チェックボックス", R.drawable.ic_check_box, SnippetKind.CHECKBOX),
                    Triple("箇条書き", R.drawable.ic_format_list_bulleted, SnippetKind.BULLET),
                    Triple("番号付きリスト", R.drawable.ic_format_list_numbered, SnippetKind.NUMBERED),
                    Triple("表", R.drawable.ic_table, SnippetKind.TABLE),
                ).forEach { (label, icon, kind) ->
                    DropdownMenuItem(
                        text = { Text(label) },
                        leadingIcon = { Icon(painterResource(icon), contentDescription = null) },
                        onClick = {
                            plusMenu = false
                            vm.insert(kind)
                        },
                    )
                }
            }
        }
        Box {
            IconButton(onClick = { palette = true }) {
                Icon(painterResource(R.drawable.ic_palette), contentDescription = "色")
            }
            DropdownMenu(expanded = palette, onDismissRequest = { palette = false }) {
                Row(Modifier.padding(horizontal = 12.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    NoteColors.keys.forEach { (key, label) ->
                        val dark = LocalDarkTheme.current
                        Box(
                            Modifier
                                .size(40.dp)
                                .clip(CircleShape)
                                .background(NoteColors.background(key, dark))
                                .border(
                                    if (key == ui.color) 2.dp else 1.dp,
                                    if (key == ui.color) MaterialTheme.colorScheme.primary else fg.copy(alpha = 0.3f),
                                    CircleShape,
                                )
                                .clickable {
                                    palette = false
                                    vm.setColor(key)
                                },
                            contentAlignment = Alignment.Center,
                        ) {
                            if (key == ui.color) {
                                Icon(
                                    painterResource(R.drawable.ic_check),
                                    contentDescription = label,
                                    tint = NoteColors.content(dark),
                                    modifier = Modifier.size(20.dp),
                                )
                            }
                        }
                    }
                }
            }
        }
        Text(
            updatedLabel(ui),
            style = MaterialTheme.typography.labelSmall,
            color = fg.copy(alpha = 0.7f),
            modifier = Modifier.weight(1f).padding(horizontal = 8.dp),
        )
        if (ui.editing) {
            TextButton(onClick = vm::stopEditing) { Text("完了", color = fg) }
        }
        Box {
            IconButton(onClick = { more = true }) {
                Icon(painterResource(R.drawable.ic_more_vert), contentDescription = "その他")
            }
            DropdownMenu(expanded = more, onDismissRequest = { more = false }) {
                if (ui.attachments.isNotEmpty()) {
                    DropdownMenuItem(
                        text = { Text("添付ファイル（${ui.attachments.size}）") },
                        leadingIcon = { Icon(painterResource(R.drawable.ic_attach_file), contentDescription = null) },
                        onClick = {
                            more = false
                            showAttachments = true
                        },
                    )
                }
                if (ui.id != null) {
                    DropdownMenuItem(
                        text = { Text("履歴") },
                        leadingIcon = { Icon(painterResource(R.drawable.ic_history), contentDescription = null) },
                        onClick = {
                            more = false
                            vm.openHistory()
                        },
                    )
                }
                DropdownMenuItem(
                    text = { Text("ごみ箱へ") },
                    leadingIcon = { Icon(painterResource(R.drawable.ic_delete), contentDescription = null) },
                    onClick = {
                        more = false
                        vm.trash()
                    },
                )
                DropdownMenuItem(
                    text = { Text("共有") },
                    leadingIcon = { Icon(painterResource(R.drawable.ic_share), contentDescription = null) },
                    onClick = {
                        more = false
                        val t = vm.title.text.toString()
                        val c = vm.content.text.toString()
                        val send = Intent(Intent.ACTION_SEND).apply {
                            type = "text/plain"
                            if (t.isNotBlank()) putExtra(Intent.EXTRA_SUBJECT, t)
                            putExtra(Intent.EXTRA_TEXT, if (t.isNotBlank()) "$t\n\n$c" else c)
                        }
                        context.startActivity(Intent.createChooser(send, null))
                    },
                )
            }
        }
    }
}

/** 「12:30 に更新」「この端末で 12月20日 に更新」 */
@Composable
private fun updatedLabel(ui: EditorUi): String {
    val ms = ui.updatedAtMs ?: return if (ui.id == null) "新しい付箋" else ""
    val context = LocalContext.current
    val flags = if (DateUtils.isToday(ms)) DateUtils.FORMAT_SHOW_TIME else DateUtils.FORMAT_SHOW_DATE
    val time = DateUtils.formatDateTime(context, ms, flags)
    val where = if (ui.editedHere) "この端末で " else ""
    val conflict = if (ui.conflict) "（競合あり）" else ""
    return "$where$time に更新$conflict"
}

/** 編集中の簡単な色分け（見出し・リストの印・チェックボックス・コード） */
private fun markdownHighlight(accent: Color, fg: Color) = OutputTransformation {
    val text = asCharSequence().toString()
    var inFence = false
    var lineStart = 0
    while (lineStart <= text.length) {
        val end = text.indexOf('\n', lineStart).let { if (it < 0) text.length else it }
        val line = text.substring(lineStart, end)
        val trimmed = line.trimStart()
        val indent = line.length - trimmed.length
        when {
            trimmed.startsWith("```") || trimmed.startsWith("~~~") -> {
                inFence = !inFence
                addStyle(SpanStyle(color = fg.copy(alpha = 0.5f), fontFamily = FontFamily.Monospace), lineStart, end)
            }
            inFence -> addStyle(SpanStyle(fontFamily = FontFamily.Monospace), lineStart, end)
            HEADING.matchesAt(line, 0) ->
                addStyle(SpanStyle(fontWeight = FontWeight.Bold, color = accent), lineStart, end)
            else -> LIST_MARKER.matchAt(trimmed, 0)?.let { m ->
                val s = lineStart + indent
                addStyle(SpanStyle(color = accent, fontWeight = FontWeight.Bold), s, s + m.value.length)
            }
        }
        if (!inFence) {
            CODE_SPAN.findAll(line).forEach { m ->
                addStyle(
                    SpanStyle(fontFamily = FontFamily.Monospace, background = fg.copy(alpha = 0.08f)),
                    lineStart + m.range.first,
                    lineStart + m.range.last + 1,
                )
            }
        }
        lineStart = end + 1
    }
}

private val HEADING = Regex("#{1,6} ")
private val LIST_MARKER = Regex("""([-*+]|\d+\.) (\[[ xX]\] )?""")
private val CODE_SPAN = Regex("`[^`\n]+`")
