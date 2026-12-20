package com.gskraft.fusen.ui.trash

import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.material3.TopAppBar
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.painterResource
import androidx.lifecycle.ViewModel
import androidx.lifecycle.ViewModelProvider
import androidx.lifecycle.ViewModelProvider.AndroidViewModelFactory.Companion.APPLICATION_KEY
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.viewModelScope
import androidx.lifecycle.viewmodel.initializer
import androidx.lifecycle.viewmodel.viewModelFactory
import com.gskraft.fusen.FusenApplication
import com.gskraft.fusen.R
import com.gskraft.fusen.data.FusenRepository
import com.gskraft.fusen.ffi.NoteSummary
import com.gskraft.fusen.ui.notes.NoteGrid
import com.gskraft.fusen.ui.notes.NoteSection
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.onStart
import kotlinx.coroutines.launch

/** ごみ箱（今は見るだけ。復元・完全削除は Phase F） */
class TrashViewModel(private val repo: FusenRepository) : ViewModel() {
    private val _notes = MutableStateFlow<List<NoteSummary>?>(null)
    val notes: StateFlow<List<NoteSummary>?> = _notes

    init {
        viewModelScope.launch {
            repo.changes.onStart { emit(Unit) }.collect {
                runCatching { repo.listTrash() }.onSuccess { _notes.value = it }
            }
        }
    }

    object Factory : ViewModelProvider.Factory by viewModelFactory({
        initializer {
            TrashViewModel((this[APPLICATION_KEY] as FusenApplication).repository)
        }
    })
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun TrashScreen(vm: TrashViewModel, openDrawer: () -> Unit) {
    val notes by vm.notes.collectAsStateWithLifecycle()
    Scaffold(
        topBar = {
            TopAppBar(
                title = { Text("ごみ箱") },
                navigationIcon = {
                    IconButton(onClick = openDrawer) {
                        Icon(painterResource(R.drawable.ic_menu), contentDescription = "メニュー")
                    }
                },
            )
        },
    ) { padding ->
        val list = notes
        when {
            list == null -> Unit
            list.isEmpty() -> Box(Modifier.fillMaxSize().padding(padding), contentAlignment = Alignment.Center) {
                Text(
                    "ごみ箱は空です",
                    style = MaterialTheme.typography.bodyLarge,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
            else -> NoteGrid(
                sections = listOf(NoteSection(null, false, list)),
                badges = emptyMap(),
                grid = true,
                modifier = Modifier.fillMaxSize().padding(padding),
            )
        }
    }
}
