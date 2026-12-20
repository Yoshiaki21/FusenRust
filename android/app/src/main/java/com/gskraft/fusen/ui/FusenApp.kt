package com.gskraft.fusen.ui

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.DrawerValue
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalDrawerSheet
import androidx.compose.material3.ModalNavigationDrawer
import androidx.compose.material3.NavigationDrawerItem
import androidx.compose.material3.NavigationDrawerItemDefaults
import androidx.compose.material3.Text
import androidx.compose.material3.rememberDrawerState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.unit.dp
import androidx.lifecycle.viewmodel.compose.viewModel
import com.gskraft.fusen.R
import com.gskraft.fusen.ui.notes.NotesScreen
import com.gskraft.fusen.ui.notes.NotesViewModel
import com.gskraft.fusen.ui.settings.SettingsScreen
import com.gskraft.fusen.ui.settings.SettingsViewModel
import com.gskraft.fusen.ui.trash.TrashScreen
import com.gskraft.fusen.ui.trash.TrashViewModel
import kotlinx.coroutines.launch

/** ドロワーの行き先（docs/android-spec.md 7.1） */
enum class Destination(val label: String, val icon: Int) {
    Notes("付箋", R.drawable.ic_sticky_note_2),
    Trash("ごみ箱", R.drawable.ic_delete),
    Settings("設定", R.drawable.ic_settings),
}

/** アプリ全体: ドロワーと画面の切り替え */
@Composable
fun FusenApp() {
    var dest by rememberSaveable { mutableStateOf(Destination.Notes) }
    val drawer = rememberDrawerState(DrawerValue.Closed)
    val scope = rememberCoroutineScope()
    val openDrawer: () -> Unit = { scope.launch { drawer.open() } }

    // 一覧以外では戻るで一覧へ
    BackHandler(enabled = dest != Destination.Notes && !drawer.isOpen) { dest = Destination.Notes }

    ModalNavigationDrawer(
        drawerState = drawer,
        drawerContent = {
            ModalDrawerSheet {
                Text(
                    "FusenRust",
                    style = MaterialTheme.typography.titleLarge,
                    modifier = Modifier.padding(horizontal = 28.dp, vertical = 20.dp),
                )
                Destination.entries.forEach { d ->
                    NavigationDrawerItem(
                        label = { Text(d.label) },
                        icon = { Icon(painterResource(d.icon), contentDescription = null) },
                        selected = d == dest,
                        onClick = {
                            dest = d
                            scope.launch { drawer.close() }
                        },
                        modifier = Modifier.padding(NavigationDrawerItemDefaults.ItemPadding),
                    )
                }
            }
        },
    ) {
        when (dest) {
            Destination.Notes -> NotesScreen(viewModel(factory = NotesViewModel.Factory), openDrawer)
            Destination.Trash -> TrashScreen(viewModel(factory = TrashViewModel.Factory), openDrawer)
            Destination.Settings -> SettingsScreen(viewModel(factory = SettingsViewModel.Factory), openDrawer)
        }
    }
}
