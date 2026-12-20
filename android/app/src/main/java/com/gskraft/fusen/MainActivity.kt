package com.gskraft.fusen

import android.content.Intent
import android.net.Uri
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.core.content.IntentCompat
import com.gskraft.fusen.data.SharedContent
import com.gskraft.fusen.ui.FusenApp
import com.gskraft.fusen.ui.theme.FusenTheme

/** 単一 Activity。画面は Compose で描く */
class MainActivity : ComponentActivity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        // 「共有」で起動された（作り直しのときは処理済みなので見ない）
        if (savedInstanceState == null) receiveShare(intent)
        setContent {
            FusenTheme {
                // 共有から作った付箋を閉じたら、共有したアプリに戻る
                FusenApp(onShareDone = ::finish)
            }
        }
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        receiveShare(intent)
    }

    private fun receiveShare(intent: Intent?) {
        val uris = when (intent?.action) {
            Intent.ACTION_SEND -> listOfNotNull(
                IntentCompat.getParcelableExtra(intent, Intent.EXTRA_STREAM, Uri::class.java),
            )
            Intent.ACTION_SEND_MULTIPLE -> IntentCompat.getParcelableArrayListExtra(
                intent,
                Intent.EXTRA_STREAM,
                Uri::class.java,
            ).orEmpty()
            else -> return
        }
        val share = SharedContent(
            subject = intent.getStringExtra(Intent.EXTRA_SUBJECT),
            text = intent.getCharSequenceExtra(Intent.EXTRA_TEXT)?.toString(),
            uris = uris,
        )
        if (share.text.isNullOrBlank() && share.subject.isNullOrBlank() && uris.isEmpty()) return
        (application as FusenApplication).repository.pendingShare.value = share
    }
}
