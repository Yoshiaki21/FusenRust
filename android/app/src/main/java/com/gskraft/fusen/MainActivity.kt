package com.gskraft.fusen

import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.activity.viewModels
import com.gskraft.fusen.ui.MainScreen
import com.gskraft.fusen.ui.MainViewModel
import com.gskraft.fusen.ui.theme.FusenTheme

/** 単一 Activity。画面は Compose で描く */
class MainActivity : ComponentActivity() {
    private val viewModel: MainViewModel by viewModels { MainViewModel.Factory }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        setContent {
            FusenTheme {
                MainScreen(viewModel)
            }
        }
    }
}
