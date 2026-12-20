package com.gskraft.fusen.ui.editor

import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.produceState
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp

/** 添付の画像を読む（`attachment://` の ID と縦横の上限のピクセル）。FusenApp で repository の image を渡す */
val LocalImageLoader = staticCompositionLocalOf<suspend (String, Int) -> ImageBitmap?> { { _, _ -> null } }

private const val SCHEME = "attachment://"

/** 画像の読み込みの状態 */
private sealed interface ImageState {
    data object Loading : ImageState
    data object Failed : ImageState
    data class Ready(val bitmap: ImageBitmap) : ImageState
}

/**
 * `attachment://<id>` の画像。実体がなければサーバーから取得し、読み込むまでは淡い枠を出す。
 * `crop` なら [height] の高さで切り抜く（カードの上部）。そうでなければ幅いっぱいに縦横比を保って出す
 */
@Composable
fun AttachmentImage(
    url: String,
    alt: String,
    maxPx: Int,
    fg: Color,
    modifier: Modifier = Modifier,
    crop: Boolean = false,
    height: Dp = 160.dp,
    onClick: (() -> Unit)? = null,
    onLongClick: (() -> Unit)? = null,
) {
    val loader = LocalImageLoader.current
    val id = url.removePrefix(SCHEME).takeIf { url.startsWith(SCHEME) }
    val state by produceState<ImageState>(ImageState.Loading, id, maxPx) {
        value = id?.let { loader(it, maxPx) }?.let { ImageState.Ready(it) } ?: ImageState.Failed
    }
    val shape = RoundedCornerShape(8.dp)
    when (val s = state) {
        is ImageState.Ready -> Image(
            bitmap = s.bitmap,
            contentDescription = alt,
            contentScale = if (crop) ContentScale.Crop else ContentScale.FillWidth,
            // カードの上部（crop）はカードの角で切り抜かれるので、画像の角は丸めない
            modifier = (if (crop) modifier.fillMaxWidth().height(height) else modifier.fillMaxWidth().clip(shape))
                .then(
                    if (onClick != null || onLongClick != null) {
                        Modifier.combinedClickable(onClick = { onClick?.invoke() }, onLongClick = onLongClick)
                    } else {
                        Modifier
                    },
                ),
        )
        ImageState.Loading -> Box(
            modifier.fillMaxWidth().height(height).clip(shape).background(fg.copy(alpha = 0.08f)),
        )
        ImageState.Failed -> Box(
            modifier.fillMaxWidth().clip(shape).background(fg.copy(alpha = 0.08f)),
            contentAlignment = Alignment.CenterStart,
        ) {
            Text(
                "🖼 ${alt.ifEmpty { "画像" }}（表示できません）",
                style = MaterialTheme.typography.bodyMedium.copy(color = fg.copy(alpha = 0.7f)),
                modifier = Modifier.padding(12.dp),
            )
        }
    }
}
