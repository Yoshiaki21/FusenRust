package com.gskraft.fusen

import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import com.gskraft.fusen.ui.FusenApp
import com.gskraft.fusen.ui.theme.FusenTheme

/** 単一 Activity。画面は Compose で描く */
class MainActivity : ComponentActivity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        setContent {
            FusenTheme {
                FusenApp()
            }
        }
    }
}
